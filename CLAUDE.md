# Schatter

Self-hosted voice and text chat: a Rust server (`server/`), a Svelte client
(`client/`) and an Electron shell around it (`desktop/`). `core/` is the
core of a client in Rust (identity, session, state, voice), `proto/` the
strings that get signed, which server and core both take from there, `mls/`
encrypted channels for both and for the browser (no server serves them yet), and
`native/` a desktop client on the core (its own workspace: see
`native/README.md`, and never run `cargo update` there). `android/` is an app
for Android on the core too (Kotlin, its Rust side `android/rust` a workspace
of its own: see `android/README.md`). How it works and
why is in `docs/ARCHITECTURE.md`; read it before changing the protocol.

## Both clients, always together

The web client (`client/`, also inside `desktop/`) and the native one
(`native/`) are two clients of equal rank. A feature, a change to how
something behaves and a fix of what both have go into both in the same
change, with a test in each and the same words (`client/src/locales`, which
`native/` reads too). Where one cannot have it (a system's own dialog, say),
say so and why, in `native/INVENTORY.md` and when reporting the work.

## The server trusts no client

Schatter is free software, so clients other than the one in this repository
are certain: forks, bots, broken ports, hostile ones. Every change under
`server/` is held to the rules in
`docs/ARCHITECTURE.md` → "Clients are not trusted". They come first, before
convenience and before brevity. In short:

- Check every field on the server (type, length, range, form) before it is
  used, stored or passed on. A check in the client protects nothing.
- Give everything an end: every text, list and number, and anything a member
  can add to (a table, a list in `ready`, a frame).
- Decide authority at every request from the database, never from what the
  client says or what held when it connected.
- Put whatever is stored, fans out or costs work on a budget in
  `server/src/budget.rs`. Budgets are the member's, shared by their
  connections and kept across reconnects.
- A request that changes nothing is not broadcast and not logged.
- Never index, `unwrap` or do unchecked arithmetic on client input. A
  failure ends the request, never the process.
- Do not pass on what would mislead or break an honest client.
- Keep errors short; refuse what someone may not see like what is not there.
- Each new request or rule gets a test in `server/tests/protocol.rs` where a
  client misbehaves. Say so plainly when a gap is left open, and list it
  under "Known gaps" in the architecture document.

## The core trusts no server

`core/` holds a server to what the server holds a client to
(`docs/ARCHITECTURE.md` → "The Rust core"). In short: the server proves its
key before it is told anything; every signature that passes through is
checked; nothing a server, a network or a file sends may panic, hang or
grow without end; what goes wrong is an `Error` or a closed session. Each
new frame or rule gets a test in `core/tests/hostile.rs` where a server
misbehaves, and a line in the frames of `core/tests/damaged.rs`.
`native/` is held to the same: what arrives from a server, as a frame or
as media, ends a call or a connection at worst, and starts no more
threads, queues or pictures than `docs/ARCHITECTURE.md` → "The native
client" names.

## Checks

```bash
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
pnpm --dir client check
pnpm --dir client test
node e2e/smoke.mjs   # needs `pnpm --dir client build` and `cargo build`
node e2e/older.mjs   # the client against a server that lists fewer features; same needs
node e2e/hostile.mjs   # the client against a server that lies; same needs
node e2e/encrypted.mjs   # encrypted channels, several people and devices; same needs
node e2e/hostile-encrypted.mjs   # the same against a server that lies; same needs
node e2e/render.mjs   # what a hostile server can make the page draw; same needs
node e2e/bots.mjs   # who is a bot, and what the buttons under its messages do; same needs
node e2e/voice-local.mjs   # what the browser's voice keeps running; same needs
node e2e/views.mjs   # what counts as read, and two tabs' list of servers; same needs

# after a change to what the client draws or keeps moving: note what it costs (docs/testing.md → "What the client costs")
node e2e/perf.mjs && node e2e/perf.mjs --desktop   # same needs, and `npm ci` in desktop/; commit the lines added to docs/perf/runs.jsonl

# after a change under native/, core/ or proto/ (needs the libraries in native/README.md):
(cd native && cargo fmt --all && cargo clippy --workspace --all-targets && cargo test --workspace && ./e2e.sh && ./interop.sh)

# after a change under android/, core/, proto/, native/crates/ or client/src/locales (needs the Android SDK, android/README.md):
(cd android/rust && cargo fmt && cargo clippy --all-targets && cargo test)
(cd android && ./gradlew :app:testDebugUnitTest :app:lintDebug -Pabi=x86_64)

# after a change under server/, core/ or proto/: the fuzz and attack crates, each its own workspace, still build
(cd fuzz && cargo check --locked --all-targets) && (cd fuzz-core && cargo check --locked --all-targets)
(cd fuzz-markup/rust && cargo check --locked --all-targets --features fuzz) && (cd attack && cargo check --locked)

# after a change under mls/ or proto/, or to Cargo.lock: the browser's module is the one the source gives
mls/build.sh && mls/build.sh --check   # needs Rust 1.100.1 with wasm32-wasip1, and `pnpm --dir client install`
(cd fuzz-mls && cargo check --locked --all-targets)

# after a change under native/src/film/, native/src/leveldb.rs or native/src/idb.rs: their fuzz crate still builds
(cd fuzz-native && cargo check --locked --all-targets)
```
