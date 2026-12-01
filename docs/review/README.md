# Review, December 2026

24 separate sessions reviewed Schatter on 2026-12-01, each in its own cloud
container and each against the rules in `CLAUDE.md` and
`docs/ARCHITECTURE.md`. Sessions 01–20 read one area of the code each. Sessions 21–23
fuzzed the parsers, and session 24 attacked a running server with hostile
clients. Each wrote one report in this directory. This page merges them:
findings several reviewers made are counted once, ranked across reports, and
grouped by the one fix that closes many of them.

No code was changed. The fuzz harnesses and the attack harness live on their
own branches (`claude/review-21-fuzz-server`, `-22-fuzz-core`,
`-23-fuzz-markup`, `-24-live-attack`); `attack/run.sh` reruns session 24.

> **Status.** All 24 reports are in.
> Findings marked *read* were found by reading the code only. Those
> marked *run* were reproduced or measured. A verification pass of the *read*
> findings in the first table is still to come.

## Reports

| # | Area | High | Med | Low | Info |
|---|---|---|---|---|---|
| [01](01-server-handshake.md) | Server: handshake, auth, invites, bans | 0 | 2 | 2 | 2 |
| [02](02-server-requests.md) | Server: every request handler (~60-row checklist) | 0 | 1 | 7 | 1 |
| [03](03-server-db.md) | Server: database, stored state | 0 | 2 | 7 | 4 |
| [04](04-server-voice.md) | Server: voice engine | 0 | 2 | 5 | 2 |
| [05](05-server-budgets.md) | Server: budgets, limits, config | 0 | 2 | 5 | 3 |
| [06](06-server-http.md) | Server: HTTP, files, TLS | 0 | 2 | 5 | 5 |
| [07](07-server-visibility.md) | Server: roles, who sees what | 0 | 1 | 6 | 4 |
| [08](08-server-tests.md) | Server: test coverage, mutation testing | 0 | 6 | 8 | 2 |
| [09](09-core-session.md) | Core: session, wire, verification | 0 | 2 | 5 | 4 |
| [10](10-core-state.md) | Core: state, voice, identity, HTTP | 2 | 0 | 5 | 5 |
| [11](11-signing.md) | Signed strings and crypto, all clients | 0 | 1 | 3 | 6 |
| [12](12-native-net.md) | Native: networking, storage | 2 | 4 | 3 | 4 |
| [13](13-native-media.md) | Native: audio, video, capture | 1 | 4 | 4 | 4 |
| [14](14-games.md) | Games and tables | 0 | 0 | 4 | 3 |
| [15](15-native-ui.md) | Native: UI, hostile content, parity | 1 | 3 | 6 | 2 |
| [16](16-client-protocol.md) | Web client: state and protocol | 1 | 4 | 9 | 1 |
| [17](17-client-render.md) | Web client: rendering, XSS, CSP | 0 | 1 | 4 | 2 |
| [18](18-voice-desktop.md) | Web voice, Electron shell, updates | 0 | 2 | 6 | 3 |
| [19](19-docs.md) | Docs against code | 3 | 12 | 30 | 6 |
| [20](20-build.md) | Build, CI, release, dependencies | 3 | 4 | 8 | 3 |
| [21](21-fuzz-server.md) | Fuzz: server parsers, in-process sessions, HTTP (≈ 9.5 CPU-h, 1.36 G execs) | 0 | 0 | 0 | 4 |
| [22](22-fuzz-core.md) | Fuzz: core parsers, state sequences, real sessions | 0 | 2 | 2 | 2 |
| [23](23-fuzz-markup.md) | Fuzz: markup, both clients (≈ 2 h CPU) | 0 | 2 | 2 | 4 |
| [24](24-live-attack.md) | Live hostile clients against a running server | 0 | 2 | 3 | 3 |

## What holds

Several reviewers checked the same rules from different sides. These held
everywhere they were checked:

- **The server survives.** Session 24 sent about 40 malformed frames, HTTP garbage, 3000 bad TLS
  handshakes, floods, churn from 200 addresses and 25 minutes of voice churn.
  None of it caused a panic or crash, or a log line an attacker could force (24).
  Six cargo-fuzz targets then ran about 1.36 billion executions: signed frame
  scripts against an in-process server, HTTP with live files and tickets,
  SDP, media and the signed strings. They found no panic, hang, OOM or broken
  invariant. Coverage was ws.rs 77 %, db.rs 73 %, voice.rs 43 %, with no UDP
  media path (21).
- **The core does not crash.** Eight targets, including whole sessions over a real
  socket and the str0m and HTTP paths under AddressSanitizer, found no panic and
  no hang. They found only the growth listed below (22).
- **Budgets belong to the member.** They are shared across connections and do not
  refill on reconnect. This held for 12 budgets plus logins and requests,
  over 8 parallel connections (05, 24).
- **Authority comes from the database on every request.** Check and write
  run in one turn. SQL is parameterised. Cascades leave nothing that grants access (01, 03, 07).
- **The handshake.** The server proves its key first. Signed strings bind the server
  and host. Login is one turn, with no ban/kick race (01, 09).
- **Signed strings agree across languages.** All 329 TS-vs-Rust payload cases
  were byte-identical (11).
- **No script injection in the web client.** There is no `{@html}` or `innerHTML`,
  and every href is an absolute http(s) URL. Fuzzing found nothing that runs, and the CSP
  would stop a script if one got in (17, 23).
- **HTTP files.** Path traversal is blocked. Size caps are enforced while streaming,
  file types are sniffed on the server with a CSP sandbox and `nosniff`, Range is parsed
  safely, and slowloris times out (06).
- **Games.** Neither a server nor a peer can make a client run a module of its choosing (14).
- **Electron.** `contextIsolation`, the sandbox and no `nodeIntegration` are set, and only
  `app://` pages load. The updater checks HTTPS, path, hash and size, and refuses
  downgrades (18).
- **CI hygiene.** Actions are pinned by SHA with least-privilege permissions,
  and no script injection was found (20).
- **The checks in `CLAUDE.md` pass.** That covers `fmt`, `clippy`, `cargo test`
  (93 unit + 109 protocol + 2 rtc), the client check/test/build, `smoke.mjs` (111 steps) and
  `older.mjs` (13 steps). They were not run for `native/`, whose system libraries are missing
  in the cloud containers (08, 19, 20).

## Fix first

Ranked across all reports. *run* means reproduced or measured; *read* means
found by reading the code.

| # | Finding | Where | Seen by | Proof |
|---|---|---|---|---|
| 1 | A crafted soundboard sound (MP4, `lpcm`, `frames_per_packet = u32::MAX`) makes symphonia allocate ~64 GiB and **aborts every native client** that receives it; `catch_unwind` cannot catch an allocation failure. Check whether the server checks uploaded sounds at all | `native/src/sounds.rs:90` | R13-1 | run (decoder), read (container) |
| 2 | **Clients act on what they have not verified.** Notifications and the inbox show text before the signature check. `deleted` is applied unsigned. History filed under the channel asked for is checked against the channel named, so a message signed for `#A` shows verified in `#B`. Audit entries without `sig` are never checked, so a server can show a ban as any moderator's | `server.svelte.ts:1729-1759, 1124, 1014`; `core/src/verify.rs:243` | R16-1, R16-2, R11-1, R09-1, R10-8, R16-11 | read; R11-1 read |
| 3 | **Client limits count items, not bytes.** The core keeps 2000 log slots per channel of up to 16 MB each (300 × 1 MB were kept: 315 MB in one log). The event queue holds 256 frames of any size (21 → 578 MB measured). The native picture cache holds 400 pictures, ~1.5 GB, and thrashes. Native downloads hold up to 2 GiB each. Web logs have no end | `core/src/state.rs:20-33`, `session.rs:123`; `native/src/ui.rs:409`, `net.rs:2577`; `server.svelte.ts:1841` | R10-1, R22-1, R09-2, R10-12, R15-1, R12-6, R16-3 | run (core, also by fuzzing), read (native, web) |
| 4 | Every `voice_offer` adds its ICE candidates to str0m for good, and offers are unlimited. Processing grows from 0.6 s to 37 s per offer by the 36th, and **the call hangs** | `core/src/voice.rs:252-289` | R10-2 | run |
| 5 | A server name over 256 KiB makes the native `server.json` unreadable. **Every server is refused on every start** until the file, with every pinned key, is deleted. Repeated `file_ticket` frames each start an upload holding a full copy of the file (OOM) | `native/src/net.rs:1194`, `store.rs:287,630`; `net.rs:2256-2300` | R12-1, R12-2 | read |
| 6 | **Privacy in calls.** The server never enforces a member's own `muted` flag, so a client can show as muted while its mic is forwarded. Switching mics leaves the new stream open after leaving. A share whose saved window or monitor is missing falls back to the **whole screen** | `server/src/app.rs:1253-1279`; `voice.svelte.ts:704-734`; `video/src/capture.rs:222`, `capture_windows.rs:155` | R04-2, R18-1, R13-2 | read |
| 7 | The native TLS stack (`native/Cargo.lock`: rustls 0.23.33, rustls-webpki 0.103.7) carries 9 RustSec advisories, among them acceptance of distrusted intermediates and a PQ downgrade, plus more in tokio, bytes and url. The root lock is fixed. **Needs a decision**: `CLAUDE.md` forbids `cargo update` in `native/`, while `cargo update -p … --precise` would fix only these | `native/Cargo.lock` | R20-2, R20-6 | run (advisory match by hand) |
| 8 | **Nothing runs the checks automatically.** No CI runs on PRs or `main`. Of 29 mutants of `ws.rs`, 27 survived. Most budgets, the timeout check on 7 requests, the id caps and the SDP size limits can be deleted with the suite still green. `release.yml` has never published (0 releases) | `.github/workflows/`; `server/tests/protocol.rs` | R20-1, R20-3, R20-4, R08-2..6 | run |
| 9 | A server's group or sound colour goes into `style:` unchecked. A `;` adds CSS, which drew a full-window overlay that took every click and fetched an outside URL (Chromium; desktop app and second servers) | `Members.svelte:74`, `Soundboard.svelte:175`; source `server.svelte.ts:1586` | R17-1 | run |
| 10 | An invite keeps admitting after its maker loses the right to invite (timeout, demotion, `invites_by = mod`). Before `auth`, binary frames and pings have no budget: 1 GB in 3 s on one connection | `server/src/db.rs:1826`; `ws.rs:320-328` | R01-1, R01-2 | run |
| 11 | A timed-out member keeps their seat and keeps receiving `table_data`; the doc says they are taken off. No test | `server/src/ws.rs:1495, 1523` | R19-2 | read |
| 12 | HTTP/2 (h2c, and h2 inside TLS) is served on the public port though the doc says HTTP/1.1 only. `axum-server`'s `.acceptor()` resets `http_version` | `server/src/lib.rs:342-363` | R24-1 | run |
| 13 | Reads without a budget. `members_get`, `presence_get`, `member_info`, `acl_get` and `read` skip `reads` and the 1 MB unread check. With 200 members flooding, an honest request took p50 175 ms and p99 374 ms, and no read was ever refused. That is **gap 12 measured much worse than documented** | `server/src/ws.rs:899, 911, 1127, 1302, 1312` | R05-2, R19-22, R24 | run |
| 14 | No HTTP budget at all. Anonymous keep-alive connections loop `/api/file/<hash>` and `/api/avatar/<hex>` against the locked DB (5000 pipelined requests in 0.37 s). `/f/` has no per-member budget. The storage quota is the server's, not the member's: one member fills 5 GB in 10 days and uploads stop for all | `server/src/web.rs:45-60, 153-160, 248-345`; `ws.rs:1593`, `files.rs:188` | R05-1, R06-1, R06-2, R06-3 | run |
| 15 | Deleted-message tombstones are walked on every `channel()`, history page and `ready` (43 ms at 200k). A partial index `(channel_id, seq) WHERE del_ts IS NULL` takes it to 0.004 ms | `server/src/db.rs:1233, 1286, 1578, 2543` | R03-1 | run |
| 16 | The server icon, sound slots and soundboard change the server unsigned and are never audited, against "There is no other way to change the server". Gap 10 names only the soundboard | `server/src/ws.rs:1026-1125` | R07-1, R02-5 | read |
| 17 | Markup is quadratic in both clients: `closing()`, the trailing-punctuation regex, unclosed fences. 50 hostile messages freeze the web tab for 1.1–1.7 s. Native re-parses every message once a second while an ephemeral message is shown; its unit test allows 5 s | `client/src/lib/markup.ts:24, 47, 113`; `native/src/ui/markup.rs:117-135, 233` | R23-1, R23-2, R23-4, R17-2, R15-3 | run |
| 18 | A moderator's voice mute lives only in memory, so every restart lifts it | `server/src/app.rs:270-274` | R04-1 | read |
| 19 | No Electron fuses. The packaged app honours `SCHATTER_CLIENT`, which swaps the page while keeping origin `app://schatter`, keys and bridge | `desktop/package.json`, `desktop/main.js:11-16` | R18-2 | read |

## Themes: one fix, many findings

**A. Clients act before they verify.** R16-1, R16-2, R16-11, R16-15, R11-1,
R11-3, R11-8, R09-1, R10-8, R10-9. The core already does some of this right
(`state.rs:293-295` filters mis-channelled history). Make "verify, then
use" the only path in both clients: notifications, inbox, deletes, purges,
edits and audit entries alike. Ordering of edits (R10-9) and newline checks
on received ids (R11-3) belong here too.

**B. Limits on counts, not sizes, in every client.** R09-2, R10-1, R10-3,
R10-4, R10-12, R12-2, R12-6, R12-8, R15-1, R16-3, R16-6, R16-10, R14-3,
R19-3, R22-1, R22-2, R22-3. Cost belongs here too: a 40-byte `purged`
frame costs O(logs × DMs) comparisons in the core, about 0.16 s at 2000
channels and 10 000 DMs, and each repeat costs the same again (R22-3). A `ready`
listing a channel twice keeps both copies (R22-4). The rule "nothing a server sends may grow without end" holds for
lists and fails for what is in them. Give each client store a byte budget,
not a count. `damaged.rs` should also apply frames to `State`, not only parse
them (R10).

**C. Requests that change nothing are still written, logged and
broadcast.** R02-2, R02-3, R03-5, R03-12, R05-3, R07-7, R08-1, R08-11,
R24-2, R24-3, R24-4. These are `set_name`, `set_avatar`, `set_icon`, `sound_update`,
`group_update`, `acl_set`, `channel_update`, `read`, `notify_set`, `block`,
`dm_policy` and voice re-join. Some resync everyone, which amplifies gap 12. `set_card`
already compares first; that is the pattern to copy. Six reviewers found
this independently.

**D. Budgets missing outside the WebSocket.** HTTP has none (R05-1, R06-2,
R06-3). Pre-auth frames have none (R01-2). Several reads skip `reads`
(R05-2). `voice_sdp` has none although `budget.rs` says it does (R04-5). The
ephemeral relay counts declared bytes (R05-4, R05-5). Storage is server-wide
(R06-1).

**E. The roles and cases model drifted from the docs.** R02-1, R03-2,
R03-10, R07-10, R19-1, R19-4, R19-5. A fifth role `regular` decides who
earns cases. Moderators can give it, and it can widen channel access.
`cases_group` is stored, sent and audited but decides nothing, and
`NEEDS_COMPANY` is `false`. The role went in without a schema bump. Three
reviewers found it.

**F. Link spoofing.** R17-3, R17-4, R23-3, R15-11, R23-5. A U+202E before
an address draws a link to `evil.example` as `https://www.bank.com/…`
(screenshot on the `-23` branch). IDN homographs display as `apple.com`. The
server does not strip direction overrides from messages, and neither client
asks before opening a link.

**G. Leaks of what one may not see** (all low). R07-3: block counts through
`eph_sent.to`. R07-4: `forbidden` versus `not_found` for files. R07-5: the mention
check runs before the signature check. R14-1: table ids are global. R06-8: timing. R04-9:
`voice_mute` outside one's view.

## Further findings by area

Medium and above not listed in the first table, plus lows worth a line.
The full list, with failure scenarios, fixes and suggested tests, is in each report.

- **Server.** These are mostly low.
  - R03-4: one ban's `purge` rewrites a whole history under the lock.
  - R03-6: a moderator can lift an owner's ban.
  - R03-9: invite redemption and admission are not one transaction.
  - R02-4: `reactions_get` has no fixed upper bound. Past ~1700 reacting members the
    answer exceeds the 8 MB queue, and honest clients loading that message are
    disconnected.
  - R04-3: restarting a share resets watchers' connections every 2–3 minutes,
    about 10× faster than gap 13.
  - R04-4: the SSRC allowance is spent before SRTP authentication.
  - R04-7: `resync` skips `voice_reconcile` on a DB error.
  - R05-6: four `=0` settings switch off a protection silently.
  - R06-4: orphaned blobs are never swept.
  - R06-5: ACME renewal fails silently.
  - R06-10: private downloads are cacheable for a year.
  - R07-2: moving voice channels leaves stale rosters.
- **Core** (low unless marked).
  - R22-3 (medium): `purged` and `ready` cost O(logs × DMs) each.
  - R22-4: duplicate channels from `ready` are kept.
  - R09-5: `ping: 0` panics the session task.
  - R09-8: TLS 1.2 is accepted.
  - R10-5: `Call::leave` can hang.
  - R10-6: an offer lost to a full queue goes unnoticed.
  - R10-7 and R11-4: an ephemeral message can be shown again inside its window.
  - R11-2: noble's ZIP-215 and dalek's `verify_strict` disagree, so a player can split a
    mixed web/native table.
- **Native.**
  - R12-3: share threads and portal dialogs pile up.
  - R12-4: `server.json` is written from two threads without a lock.
  - R12-5: one server that stops reading stalls every server and the call for about 70 s.
  - R13-3: more than 4 decode threads run.
  - R13-4: Opus is decoded on the net thread without a rate limit.
  - R13-5: after 256 gains, a mute to 0 silently stops applying.
  - R15-2: a mention goes to a namesake with a lower id.
  - R15-4: icon buttons have no accessible name.
- **Web client and desktop.**
  - R16-4: frames are cast, not read; one bad `dm_settings` breaks reactions and
    ephemeral messages for the session.
  - R16-5: there is no hostile-server test.
  - R16-7: a ready-then-close server is retried every second.
  - R16-12: `__proto__` keys.
  - R16-14: `older.mjs` covers 2 feature sets.
  - R18-5: `media` grants the camera.
  - R18-6: Electron 44.11.3 has 44.11.6 available.
  - R18-9: a hostile very-high version locks out updates.
- **Games.**
  - R14-2: work in imports is not fuel-charged, so one call holds the game thread
    4.1 s.
  - R14-4: the web host checks memory only after a call.
- **Fuzzing gaps.** These are still not fuzzed: the voice UDP media path, `Transfer::take`,
  `accept_answer`, a hostile pre-login handshake, and `forwarded_ip`
  (R21-4). The `proto` payload functions should `debug_assert!` that fields hold no
  newline (R21-3, which goes with R11-3).
- **Build.**
  - R20-5: the Docker image is never built in CI.
  - R20-7: the server is also tested under native's older lock.
  - R20-10: MSRV is declared only by `server`.
  - R20-11: `persist-credentials` is left at its default.
  - R20-13: `npm audit` finds 1 critical, build-time only.
- **Docs.** The 30 low findings of report 19 are mostly stale numbers and names
  (testing.md counts, README flags, `desktop.md` bridge keys, design docs
  marked "proposal" for shipped work).

## The Known gaps list

From reports 01, 04, 14, 19 and 24, against `docs/ARCHITECTURE.md` → Known gaps.

| Gap | Status |
|---|---|
| 1 | Understated: an address ban covers only addresses connected at the moment of the ban, so banning someone offline blocks no address (R01-5) |
| 9 | Confirmed: 100 addresses filled all 4096 connections, and 2 of 12 honest logins were refused (24) |
| 11 | Understated: the download key lasts 10 min past the last connection (R19-28) and lands in browser history (R17-7) |
| 12 | Worse than written: 200 flooders put honest requests at p50 175 / p99 374 ms. Slow readers cost ~60 kB, not 8 MB (24) |
| 13 | Confirmed: renegotiation came at 19.2 min. Share restarts do the same ~10× faster (R04-3) |
| 15 | Understated: the core does not read `next` from `audit` at all (R19-29) |
| 20 | Partly closed: the native client shows and sends pokes (R19-7, R15-12) |
| 21 | Wrong number: 20 M fuel is ~24 ms, not 4 ms, and imports are not charged at all (R14-2, R14-5) |
| 24 | Stale: the web client has a cases screen, and time alone in voice counts (R19-8, R19-4) |
| new | Each first-table finding not marked as already listed should be fixed or added, per `CLAUDE.md` |

## Next

1. **Verify.** Reproduce each *read* finding in the first table with a
   failing test, or rule it out: 1 (container path), 2, 5, 6, 11, 16, 18, 19.
2. **Decide on R20-2**, the targeted `cargo update -p … --precise` in `native/`.
3. **Fix by theme** (A–D above). Each fix comes with a protocol, hostile or damaged
   test that fails when the check is removed, since report 08 shows the
   current suite would not notice.
4. **Correct the docs**: report 19, and the Known gaps table above.
