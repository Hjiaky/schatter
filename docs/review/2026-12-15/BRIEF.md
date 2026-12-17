# Review, round 2 (2026-12-15): the brief

You are one of 36 reviewers of Schatter, each in its own cloud session, each
with one area from the table below. The session that started you names your
number. This is the second round: the first ran on 2026-12-01, its reports are
in `docs/review/` (`README.md` merges them, `fixes/` says what was fixed).

## Before you start

Read `CLAUDE.md`, the sections of `docs/ARCHITECTURE.md` your area touches
(always "Clients are not trusted" and the "Known gaps" table), and the first
round's reports named in your row. Do not report again what is listed there
as fixed or as a known gap, unless the fix does not hold; then say so, with
proof.

## What to look for, in this order

1. **Gaps.** Bugs, broken rules from `CLAUDE.md`, missing checks, missing
   tests, races, whatever the first round missed and whatever changed since
   (`git log --since=2026-12-02`).
2. **Performance.** Measure where you can: build it, run it, time it,
   profile it, count allocations, read query plans. A number beats a guess.
   Say what you measured on (4 cores, 15 GB here).
3. **Ideas.** Simplifications, features, better designs, each with what it
   costs and what it buys.

## Rules

- Review only. Push nothing, open no pull request, write no GitHub comment.
  You may build, run the checks, and write scratch tests and scripts locally
  to prove a finding; put the short reproduction in the report.
- Prove what you can. Mark every finding **run** (reproduced or measured) or
  **read** (from the code alone).
- Be specific: `file:line`, the scenario (who sends what, what happens then),
  a severity (High / Med / Low / Info) and the smallest fix.
- No padding. A short report of real findings beats a long one. Close with
  what you checked that held.
- Stay in your area; a line under "Seen in passing" is enough for what
  belongs to someone else.

## The report

Markdown, under 40 KB, starting `# R2-NN <area>`, findings numbered
`R2-NN-1`…, in the sections **Gaps**, **Performance**, **Ideas**, **What
held**, **Seen in passing**. Open with a table of the findings (id,
severity, run/read, one line).

Send it with the `send_message` tool of the `claude-code-remote` MCP server
(find it with ToolSearch if it is not loaded) to session
`session_01WbLruntm3xbjXYNHZfBoDj`; in two parts if it is too long. Then give
the same report as your last message.

## Areas

| # | Area | Where | First round |
|---|---|---|---|
| 01 | Server: handshake, login, invites, bans, TLS setup | `server/src/auth.rs`, the login path of `ws.rs`, `tls.rs`, `config.rs`, `main.rs` | 01 |
| 02 | Server: requests for messages, edits, reactions, ephemeral messages, DMs, channels, read state | `server/src/ws.rs`, `proto.rs`, `ephemeral.rs` | 02 |
| 03 | Server: requests for roles, moderation, server settings, cards and cases, desktop download, sounds, emoji | `server/src/ws.rs`, `cases.rs`, `desktop.rs`, `proto.rs` | 02, 07 |
| 04 | Server: database (schema, migrations, transactions, indexes, query plans against a large seeded database) | `server/src/db.rs` | 03 |
| 05 | Server: voice engine and screen sharing | `server/src/voice.rs`, `media.rs`, `server/tests/rtc.rs` | 04 |
| 06 | Server: budgets, limits, configuration | `server/src/budget.rs`, `limits.rs`, `config.rs`, every caller | 05 |
| 07 | Server: HTTP, files, uploads, downloads, the web bundle | `server/src/app.rs`, `web.rs`, `files.rs`, `tls.rs` | 06 |
| 08 | Server: who may see what, in every fan-out and in `ready` | all of `server/src` | 07 |
| 09 | Server: tests. Does every request and rule have a test where a client misbehaves? Mutation testing (`cargo-mutants`) on chosen modules | `server/tests/` | 08 |
| 10 | Server: performance and scale under load (many connections, fan-out, size of `ready`, memory per connection, SQLite on the runtime, flame graphs). `attack/` can generate load | `server/`, `attack/` | 24 |
| 11 | Server: concurrency (locks, ordering, task lifetimes, shutdown, reconnect storms, deadlocks, races between check and write) | `server/src` | 01, 03 |
| 12 | Core: session, wire, verification, TLS | `core/src/session.rs`, `wire.rs`, `verify.rs`, `tls.rs`, `error.rs` | 09 |
| 13 | Core: state, voice, identity, HTTP, ephemeral, address | `core/src/state.rs`, `voice.rs`, `identity.rs`, `http.rs`, `ephemeral.rs`, `address.rs` | 10 |
| 14 | Core: tests. A hostile test and a damaged line for every frame? State at the size of a large server | `core/tests/` | 22 |
| 15 | Signed strings and cryptography in every language | `proto/`, `server/src/proto.rs`, `core/src/verify.rs`, `client/src/lib` | 11 |
| 16 | Security architecture: identity, keys and where each client keeps them, loss, backup, rotation, trust on first use, a server that impersonates, the planned encryption and scatter mode | `docs/design/identity.md`, `docs/ARCHITECTURE.md` (Security notes, Encryption, Scatter mode), key handling in `client/`, `native/`, `core/` | 11 |
| 17 | Native: networking, storage, fetching | `native/src/net.rs`, `store.rs`, `fetch.rs`, `offer.rs`, `desktop.rs` | 12 |
| 18 | Native: audio, video, capture, sounds | `native/crates/audio`, `video`, `gate`, `native/src/stage.rs`, `play.rs`, `share_sound.rs`, `sounds.rs`, `effects.rs` | 13 |
| 19 | Native: UI, hostile content, parity with the web client | `native/src/ui.rs`, `native/src/ui/` | 15 |
| 20 | Native: performance and packaging (start time, idle CPU, memory, binary size, build time, the release path) | `native/` | 12, 13, verify-08 |
| 21 | Games and tables, on the server and in both clients | `games/`, `native/crates/game`, `server/src/tables.rs`, the game code in `client/` | 14 |
| 22 | Web client: state and protocol against a lying server | `client/src/lib` (above all `server.svelte.ts`), `e2e/hostile.mjs` | 16 |
| 23 | Web client: rendering, markup, XSS, CSP | `client/src/components`, the markup code in `client/src/lib`, `e2e/render.mjs`, `fuzz-markup/` | 17, 23 |
| 24 | Web client: voice | `client/src/lib/voice.svelte.ts` and what it uses, `client/public/gate-worklet.js`, `e2e/voice-local.mjs` | 18 |
| 25 | Desktop shell: Electron, preload, updates, memory | `desktop/` | 18, verify-07 |
| 26 | Web client: performance (bundle size, first load, long channels, many members, memory over hours, cost of reactivity), measured with Playwright | `client/` | 16 |
| 27 | Web client: usability, accessibility, languages, copy. Drive it with Playwright, look at screenshots | `client/`, `client/src/locales` | 17 |
| 28 | Docs against code | `docs/ARCHITECTURE.md`, `README.md`, `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `docs/testing.md`, `native/*.md` | 19 |
| 29 | Build, CI, release, dependencies, Docker | `.github/`, `Dockerfile`, every `Cargo.toml` and lock, `package.json`s | 20 |
| 30 | Fuzzing: what has no target or seed (above all what was added since), then run each target for a while | `fuzz/`, `fuzz-core/`, `fuzz-markup/` | 21, 22, 23 |
| 31 | Live attack: run `attack/run.sh`, compare with `attack/results/2026-12-01.jsonl`, then attack what it does not cover | `attack/` | 24 |
| 32 | Changes since the first round: every commit after 2026-12-02 read as a diff; and do the first round's fixes hold (`docs/review/fixes/`, tests marked `#[ignore = "open: R…"]`)? | `git log`, `docs/review/fixes/` | all |
| 33 | Running a server: install from the README and the Dockerfile, back up and restore, upgrade, logs, a full disk, a damaged database, a wrong clock, shutdown. Do it, do not only read it | `README.md`, `Dockerfile`, `server/src/main.rs`, `config.rs` | 20 |
| 34 | Privacy and the life of data: what is stored and logged, for how long, what deletion deletes, what metadata leaks to members and to the network | `server/`, both clients' storage | 07 |
| 35 | The clients against each other and across versions: the same frames in web, native and core; `native/interop.sh`; `e2e/older.mjs`; the "Versions" rules going forward and back | `client/`, `native/`, `core/`, `e2e/` | 15, 16 |
| 36 | Product: what is missing for everyday use, the roadmap, what people who host their own chat expect, what a moderator and an owner need | `docs/design/everyday-completeness.md`, the Roadmap, the apps themselves | — |
