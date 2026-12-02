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

> **Status.** All 24 reports are in, and 8 verifiers then tried to refute
> every *read* finding in the first table (see [Verification](#verification)).
> Each finding there is now marked *run* (reproduced or measured), with the
> severity the verifiers settled on. The reproductions are committed as tests
> marked `#[ignore = "open: R…"]`, or as scripts under `verify/`, on the
> `claude/verify-0N-*` branches.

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

Ranked across all reports, after verification. Every row was reproduced.
Severity is the verified one.

| # | Finding | Where | Seen by | Severity |
|---|---|---|---|---|
| 1 | A 558-byte MP4 soundboard sound (`lpcm` v2, `frames_per_packet = 2^32-1`) **aborts the native client** that decodes it. Symphonia asks for 64 GiB and `catch_unwind` cannot catch it. Reproduced end to end: the owner's `sound_add`, then a member fetches identical bytes, then the abort. The server checks only the magic bytes and a 256 KiB cap. Only an admin, the owner or a hostile server can send it. The web and desktop clients refuse it. Fix: refuse `max_frames_per_packet > 2^18` before `make()` | `native/src/sounds.rs:90` | R13-1, V1 | high |
| 2 | **The web client notifies before it verifies.** A message with a bad signature, "from" anyone, raises an OS notification and a saved inbox entry. Nothing marks it, and nothing ever corrects it. A message from an unknown channel raises the mention count. Reactions to your own message quote unverified text, and a forged edit of your own message is kept | `client/src/lib/server.svelte.ts:1729-1759, 1040`; `app.svelte.ts:391-432` | R16-1, R16-11, V2 | high |
| 3 | **Client limits count items, not bytes.** The core keeps 2000 log slots of up to 16 MB each (315 MB measured in one log) and an event queue of 256 frames of any size. The native picture cache took RSS from 93 to 1151 MB with 320 thumbnails, *below* its 400 limit. Past it, the cache refetched about 64 thumbnails a second. Three native downloads at once held 6 GB | `core/src/state.rs:20-33`, `session.rs:123`; `native/src/ui.rs:409`, `net.rs:2577` | R10-1, R22-1, R09-2, R15-1, R12-6, V8 | high |
| 4 | A server name over 256 KiB empties the native server list on the next start with no message, and every server fails with "server.json: too large". The pins survive in the file, so a hand edit recovers them. **Two threads write `server.json` through one shared temp file.** A stress test lost 14–21 of 40 pins and tore the file in 20 of 20 rounds. A torn file is permanent, so the lockout needs no hostile server | `native/src/net.rs:1194`, `store.rs:287, 375-467, 630` | R12-1, R12-4, V4 | high |
| 5 | Each repeated `file_ticket` frame starts another upload holding a full copy of the file. 16 frames of about 150 bytes for one 100 MiB upload added 1.7 GB of RSS | `native/src/net.rs:2256-2300` | R12-2, V4 | high |
| 6 | Every `voice_offer` adds its ICE candidates to str0m for good, and offers are unlimited. Processing grows from 0.6 s to 37 s per offer, and the call hangs | `core/src/voice.rs:252-289` | R10-2 | high |
| 7 | ~~The native TLS stack has 9 RustSec advisories (rustls 0.23.33, rustls-webpki 0.103.7).~~ **Fixed**: `cargo update -p rustls --precise 0.23.46` moved exactly rustls and rustls-webpki (0.103.17) to the root lock's versions and checksums, and nothing else. fmt, clippy, `cargo test` and `e2e.rs` pass. R20-6 (tokio, bytes, url and others in the native lock) remains open | `native/Cargo.lock` | R20-2 | done |
| 8 | **Nothing runs the checks automatically.** There is no CI on PRs or `main`, and 27 of 29 `ws.rs` mutants survive. `release.yml` has never published | `.github/workflows/`; `server/tests/protocol.rs` | R20-1, R20-3, R08 | high |
| 9 | A share whose saved window or monitor is gone captures the **whole screen** (1280×720 under Xvfb). Left-click Share and Ctrl+S reuse the saved target without asking | `native/crates/video/src/capture.rs:222`, `capture_windows.rs:155` | R13-2, V5 | medium |
| 10 | A message signed for `#mods`, served in `#general`'s history, shows as verified in `#general` (web). Core audit entries without `sig` come out unchecked, and native shows "not signed" in the same grey as "signed". The honest server sends `sig: null` for moderator deletes, so check the embedded delete signature and show the rest as the server's word | `server.svelte.ts:1014`; `core/src/verify.rs:243` | R11-1, R09-1, V2, V3 | medium |
| 11 | A server's group or sound colour goes into `style:` unchecked. A `;` adds CSS, which drew a full-window overlay that took every click and fetched an outside URL | `Members.svelte:74`, `Soundboard.svelte:175` | R17-1 | medium |
| 12 | The server forwards a member's mic while it shows them as muted. This affects **hostile clients only**: honest native sends nothing, honest web sends DTX silence. A per-peer `muted` flag that drops voice only (not `gagged`, which also drops the share) is in `r04-2-fix.patch`, and all rtc tests pass with it | `server/src/app.rs:1253-1279` | R04-2, V5 | medium |
| 13 | An invite keeps admitting after its maker loses the right to invite. Before `auth`, binary frames and pings have no budget (1 GB in 3 s) | `server/src/db.rs:1826`; `ws.rs:320-328` | R01-1, R01-2 | medium |
| 14 | Reads without a budget: `members_get`, `presence_get`, `member_info`, `acl_get` and `read`. With 200 members flooding, honest requests take p50 175 ms and p99 374 ms, and no read is refused (gap 12, worse than written). HTTP has no budget at all (5000 pipelined requests in 0.37 s). Storage is server-wide: one member fills it for all | `server/src/ws.rs:899-1312`; `web.rs:45-60`; `files.rs:188` | R05-1, R05-2, R06-1..3, R24 | medium |
| 15 | The server icon, sound slots and soundboard change the server with **0 of 5 audited** and nothing signed. Gap 10 says unsigned, not unlogged | `server/src/ws.rs:1026-1125` | R07-1, R02-5, V6 | medium |
| 16 | A moderator's voice mute is lifted by any restart. The audit log still shows the mute and no lift. It is not a Known gap | `server/src/app.rs:270-274` | R04-1, V6 | medium |
| 17 | A timed-out member keeps their table seat and keeps receiving `table_data`. Sending and joining are refused, and a guard test now passes for that part | `server/src/ws.rs:1495, 1523` | R19-2, V6 | medium |
| 18 | HTTP/2 is served on the public port, although the doc says HTTP/1.1 only (`axum-server`'s `.acceptor()` resets it) | `server/src/lib.rs:342-363` | R24-1 | medium |
| 19 | Deleted-message tombstones are walked on every history page and `ready` (43 ms at 200k). A partial index takes that to 0.004 ms | `server/src/db.rs:1233, 1286, 1578, 2543` | R03-1 | medium |
| 20 | Markup is quadratic in both clients. 50 hostile messages freeze the web tab for 1.1–1.7 s, and native re-parses every message once a second while an ephemeral message is shown | `client/src/lib/markup.ts:24, 47, 113`; `native/src/ui/markup.rs:117` | R23-1, R23-2, R17-2, R15-3 | medium |
| 21 | After 256 muted tracks, a new mute is dropped (heard at full volume). A reused track id inherits someone else's mute | `native/crates/audio/src/mixer.rs:157-166, 274-287` | R13-5, V8 | medium |

### Lowered by verification

- **R18-2 → low**: no Electron fuses, and test switches are honoured in the
  packaged app. V7 reproduced it end to end: `SCHATTER_CLIENT` ran a foreign
  page as `app://schatter`, which read the identity secret and used the bridge.
  But no remote path exists. Whoever can set the environment can already read
  the profile and replace the binary, which the user can write to by design.
  Ship the fix with code signing (gap 18): fuses off for run-as-node,
  `NODE_OPTIONS` and inspect, asar integrity on, test switches only when
  `!isPackaged`, and refuse `--remote-debugging-*`. R18-9 adds nothing
  beyond gap 18. R18-10 is true but unreachable (`frame-ancestors 'none'`).
- **R18-1 → low**: the mic is left live only if Leave lands while
  `replaceTrack` is in flight (a 0.3–10 ms window), or when it rejects.
- **R16-2, R10-8 → low/info**: an unsigned `deleted` or `purged` removes a
  verified message. In effect that is the same as the server withholding it.
  Decide whether to document it or keep the message with a mark.
- **R10-9 → info**: older edits replayed live show as verified. That is
  fixable in `State`. On reload a server can serve any earlier signed
  version, which belongs in Known gaps.
- **R11-3 stays low** and is confirmed: `"3\nyes"` re-split as id `…\n1000`,
  ts 3, text `yes` verifies. Fix it with id, newline and ts-range checks in `verify::*`.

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

## Verification

| # | Branch | Findings | Verdict |
|---|---|---|---|
| [V1](verify-01-soundboard.md) | `claude/verify-01-soundboard` | R13-1 | confirmed end to end; admin, owner or hostile server only |
| [V2](verify-02-web-verify.md) | `claude/verify-02-web-verify` | R16-1, R11-1, R16-11, R16-2 | all confirmed; R16-11 wider; R16-2 lowered |
| [V3](verify-03-core-verify.md) | `claude/verify-03-core-verify` | R09-1, R10-8, R10-9, R11-3 | confirmed; R10-8 info; R10-9 partly |
| [V4](verify-04-native-store.md) | `claude/verify-04-native-store` | R12-1, R12-2, R12-4 | all confirmed; R12-4 worse than reported |
| [V5](verify-05-call-privacy.md) | `claude/verify-05-call-privacy` | R04-2, R18-1, R13-2 | confirmed; R04-2 hostile clients only; R18-1 lowered |
| [V6](verify-06-server-rules.md) | `claude/verify-06-server-rules` | R19-2, R04-1, R07-1 | confirmed; R19-2 partly (send/join refused) |
| [V7](verify-07-electron.md) | `claude/verify-07-electron` | R18-2, R18-9, R18-10 | R18-2 confirmed, lowered to low; others nothing beyond gap 18 |
| [V8](verify-08-native-memory.md) | `claude/verify-08-native-memory` | R15-1, R12-6, R13-5 | all confirmed with measurements |

No finding the verifiers checked was refuted outright. Five came down in
severity, and one (R12-4) went up. The native client builds in the cloud
once the libraries in `native/README.md` are installed. The `schatter`
cloud environment's setup script now installs them.

## Next

### Fixes

Fourteen fix branches followed, one per area, each with a file in
[`fixes/`](fixes/) that says per finding what was done, the test that
shows it and what was left open. They were merged together, and then
`main`, which had fixed many of the same findings its own way, was merged
in as the base: where both had a fix, main's was kept, and ours was kept
or ported on top only where main lacked the protection or ours was
stricter (merge commits `3e2cd7e` and `b00b5ab` say which, area by area).
The fixes files describe the branches before that merge; the code and
`docs/ARCHITECTURE.md` describe what holds now.

Fixed, by area:

- **Server.** Admission: an invite admits only while its maker may
  invite, in one transaction (R01-1, R03-9); a budget before login
  (R01-2); HTTP/2 refused (R24-1); main's per-address HTTP limiter; every
  read on a budget (R05-2). Storage: a share per member
  (`--storage-member-mb`, R06-1) and download budgets per member (R06-3).
  Theme C: requests that change nothing are neither written, broadcast
  nor logged. The icon, sound slots and soundboard are audited (R07-1,
  unsigned). Bans by rank (R03-6). Voice: a moderator's mute survives a
  restart (R04-1), one's own mute is enforced (R04-2), share restarts are
  free for viewers (R04-3), stream ids on trial (R04-4), `voice_sdp`
  bounded (R04-5). Files: orphans swept, the MP4 sound check, names and
  caching of downloads (R06-4..R06-11, R21-1). Database: tombstones
  indexed (R03-1), purges in batches (R03-4), schema 16 for `regular`
  (R03-10), tables per channel (R14-1), a timeout leaves every table
  (R19-2).
- **Core.** Signed strings held to the server's field rules (R11-3, R09-1),
  byte budgets in `State` (R10-1, R22-1), queues bounded in bytes (R09-2),
  offers and candidates bounded (R10-2), `Call::leave` bounded (R10-5),
  ephemeral memory across sessions (R10-7, R11-4).
- **Native.** The soundboard abort (R13-1), `server.json` under a lock
  (R12-1, R12-4), one upload per ticket (R12-2), a missing share target
  never the whole screen (R13-2), per-track gains forgotten (R13-5),
  main's picture cache with a byte budget (R15-1), downloads two at a time
  (R12-6), sends per server (R12-5), Opus rate-limited (R13-4), the lock's
  advisories (R20-2, R20-6), the three checks that failed on `main`.
- **Web client and desktop.** Verify before acting (R16-1, R16-2, R16-11,
  R11-1), colours only `#rrggbb` (R17-1), linear markup with link rules
  (R17-2..R17-4, R23-*), the browser's voice (R18-1, R18-3, R18-4, R18-7),
  Electron's fuses and the refusal of remote debugging (R18-2), the camera
  (R18-5).
- **Games.** Imports paid in fuel (R14-2), the browser's memory (R14-4),
  invitations only in their channel (R14-6).
- **Build and tests.** CI on PRs and `main`, releases after every check,
  the Docker image built, pinned and run as 10001, an advisory scan
  (R20-1, R20-3..R20-5, R20-7..R20-11, R20-14); tests for checks that had
  none, and the fuzz and attack crates in the repository (fix-14).
- **Docs.** Report 19, the Known gaps table above and every fixes file's
  doc changes, checked against the code (fix-15).

Left open, each in `docs/ARCHITECTURE.md` →
[Known gaps](../ARCHITECTURE.md#abuse-resistance): address bans (gap 1,
R01-5), server changes unsigned (10, R07-1), the download key in browser
history (11, R17-7), the turn under load (12), voice tracks (13, R04-4),
small leaks (14, R06-8, R07-8, R07-11), purges past a restart (15),
certificate expiry (18, R06-5), table replay and stopping a game (21,
R11-9, R14-7), ephemeral slots (25, R05-5), signed mention probes (26,
R07-5), sound formats and download names (27), unsigned removals (28,
R10-8, R16-15), older edits after a reload (29, R10-9), small-order keys
(30, R11-2), and the smaller ones of gap 31 (R21-3, R22-6, R16-6, R17-6,
R18-11, R12-3, R12-5, R12-6, R13-6, R20-13). Writing these docs also
found six things in the code, all fixed since (commit 8b3775d): the web
client remembered a live message as its own before checking it (R16-11,
a regression of the merge with main), took older edits within a session
(R10-9), held offers to 256 KiB where the core takes 512; `tar` under
electron-builder carried a high advisory (now held to 8.0.5); the
packaged desktop check ran in no workflow (the release runs it now); and
three comments were stale.

### Before the fixes

1. **Repair three native checks that already fail on `main`** (seen while checking R20-2; none is caused by it). `ui::i18n::every_key_the_window_asks_for_is_there` fails because `members.rs` asks for `people.details`, which has no words. `tests/look.rs` never sees "a game from the button". `interop.sh` waits for a web `member-<id>` test id that the client no longer renders.
2. **Fix by theme** (A–D above). Each fix comes with a protocol, hostile or damaged
   test that fails when the check is removed, since report 08 shows the
   current suite would not notice.
3. **Correct the docs**: report 19, and the Known gaps table above.
