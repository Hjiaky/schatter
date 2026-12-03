# Review 14: games and tables — gap report

A read of the games end to end against `CLAUDE.md`, `docs/ARCHITECTURE.md`
("Tables", "The native client", "Clients are not trusted", Known gaps) and
`docs/design/games-proposal.md`. No code was changed. Every finding below
was checked against the code at the commit reviewed; the two that are
about time were measured (§2, R14-2).

## 1. Scope

| Part | Files read |
|---|---|
| Game host (native) | `native/crates/game/src/{runtime,table,seal,shapes,sound,lib}.rs`, `tests/{hostile,pool,schrottdrift}.rs` |
| Voice gate | `native/crates/gate/src/{lib,corpus,filter}.rs`, `tests/{measure,hostile,alloc,voices}.rs` |
| Games | `games/pool/src/{lib,game,physics}.rs` (message path, strike), `games/schrottdrift/src/{game,world}.rs` (message path, `apply`, `act`), both READMEs and `Cargo.toml` |
| Native client | `native/src/ui/game.rs`, `native/src/play.rs` (invitations, `GAMES`), `native/src/net.rs` (table frames, `start_game`, `sealed`) |
| Web client | `client/src/lib/game/{runtime,thread,worker,seal,session.svelte,games,invitation}.ts`, `client/src/lib/server.svelte.ts` (`onTableData`), `client/src/lib/app.svelte.ts` (hook) |
| Server | `server/src/tables.rs`, the table requests in `server/src/ws.rs` (1451–1557), `server/src/app.rs` (1447–1540, 651, 859), `server/src/budget.rs` (budgets `tables`, `table_bytes`), `server/tests/protocol.rs` (table tests, 7647–8300) |
| Core | `core/src/session.rs` (650–690), `core/tests/hostile.rs` (798–930), only to confirm the frames are bounded before they reach `native/` |

**A note on the brief.** `native/crates/gate` is not a gate for game code:
it is the voice gate (high-pass, RNNoise, the open/close decision on the
microphone, `ARCHITECTURE.md` → "The voice gate"). It reads nothing from a
server or a game. What decides which game code runs is `play::GAMES` /
`Invitation::playable` (`native/src/play.rs:276-390`) and
`check_imports`/`config` in `native/crates/game/src/runtime.rs`. Both are
reviewed here; the voice gate is checked for hostile *audio* input only
(§5).

**Tests run** (all pass):

| Command | Result |
|---|---|
| `cd native && cargo test -p schatter-game -p schatter-gate` (debug) | game: 6 unit + 15 hostile + 5 pool + 4 schrottdrift; gate: 4 unit + 1 alloc + 8 hostile + 7 measure + 1 voices — 51 passed, 0 failed |
| `cd games/pool && cargo test --release` | 31 passed |
| `cd games/schrottdrift && cargo test --release` | 22 passed |
| A scratch probe (`native/crates/game/tests/zz_review_probe.rs`, deleted, never committed) | measures of R14-2, below |

The server's table tests (`server/tests/protocol.rs`) were read, not run
(another reviewer's area runs the server suite).

## 2. Findings

| ID | Severity | Where | In short |
|---|---|---|---|
| R14-1 | low | `server/src/tables.rs:98-118` | Table ids are one namespace for the whole server: whether a table id is in use in a channel the member cannot see can be told from the refusals (`full` vs `not_found`, and from a create that succeeds) |
| R14-2 | low (medium once modules from files land, §5.6 of the proposal) | `native/crates/game/src/runtime.rs:268-371`, `table.rs:397,480` | The imports' work is not paid for in fuel: one call that loops on `random` holds the game thread 4.1 s (release) instead of ~24 ms; a module that stays just under its fuel holds it for ~30 s per frame for ever, and a closed game's thread outlives it |
| R14-3 | low | `client/src/lib/game/thread.ts:100-104`, `session.svelte.ts:192-194`, `app.svelte.ts:148-151` | The web client's game worker has no end on what waits for it: every `table_data` is queued, unlike the native host's 256 |
| R14-4 | low | `client/src/lib/game/runtime.ts:314` vs proposal §5.4 | The browser host checks memory after a call, not the module's declared maximum before instantiating: a module may grow far beyond 16 MB inside one call, and the native and web hosts then disagree on what `memory.grow` answers |
| R14-5 | info | `runtime.rs:23-27`, `ARCHITECTURE.md` (native client: "about 4 ms"; gap 21: "after about 4 ms"), `games/pool/README.md` "Cost", proposal §5.4 | What 20 million units of fuel cost in time is said four ways; measured here a tight loop takes ~24 ms (release) |
| R14-6 | info | `native/src/ui/game.rs:44-71`, `client/src/components/GameInvite.svelte:12` | An invitation's `channel` is not held to the channel its message is in |
| R14-7 | info | `games/pool/src/game.rs:461-470`, `games/schrottdrift/src/game.rs:322-330` | Any seated player can stop a game for everyone at any moment by saying a wrong hash; not written down as such |

### R14-1 — Table ids are server-wide; the refusals tell whether one is in use elsewhere

- **Severity:** low.
- **Where:** `server/src/tables.rs:105-118` (`join`), `server/src/ws.rs:1490-1514`.
- **Rule broken:** `CLAUDE.md`: "Keep errors short; refuse what someone may not
  see like what is not there." `ARCHITECTURE.md` rule 8: "what someone may not
  see is refused in the same words as what does not exist."
- **Failure scenario.** `join` looks the id up across every channel:
  ```rust
  match self.tables.get(id) {
      Some(table) if table.channel != channel => return Err(Refused::NotFound),
      Some(_) => {}
      None if count >= MAX_TABLES || mine >= MAX_TABLES_PER_MEMBER => return Err(Refused::Full),
      None => {}
  }
  ```
  Mo can see `#text`; a table `T` is in use at `#staff`, which Mo cannot see.
  Mo sends `table_join {id: T, channel: #text}`:
  - if `T` is in use at `#staff`: `not_found`;
  - if it is not in use: Mo's table is made (or, with Mo at four tables
    or the server at 1024, `full`).
  Either way the answer differs, so Mo learns whether a game is still being
  played at a table id they know in a channel they cannot see (an id seen
  before they lost access, or quoted to them). Ids from honest clients are
  128 random bits (`play.rs:390`, `invitation.ts:77-80`), so this needs a
  known id; it is the tables' twin of the message-id leak in Known gap 14.
  `refusals_about_tables_say_little_and_alike` (`protocol.rs:8022`) compares
  a hidden table with an absent one *in a channel Mo cannot see* (both
  `not_found` from the visibility check), so it does not reach this case.
- **Known gaps?** No (gap 14 says it for messages, gap 21 does not say it for tables).
- **Suggested fix.** Key tables by `(channel, id)`: a table id is then a name
  within its channel, and `join` at another channel makes another table
  instead of refusing. `seated`, `leave`, `table_send` and the frames
  already carry the channel or can take it from the seat. If one namespace
  is kept, write the leak into gap 21.
- **Suggested test** (`server/tests/protocol.rs`): owner makes `T1` at a
  channel Mo cannot see; Mo joins `T1` at `#text` and joins an unused `T2`
  at `#text`; both answers must be the same (both a made table, or both the
  same refusal), with Mo at zero and at four tables.

### R14-2 — Work done in imports is not paid for in fuel

- **Severity:** low today (only modules built into the client run, §3);
  medium once "games anyone posts" (proposal §5.6) is built, since the host
  is then the only line between a stranger's module and the machine.
- **Where:** `native/crates/game/src/runtime.rs:268-371` (the six imports),
  `:510-546` (`call`), `native/crates/game/src/table.rs:397` (the stop flag is
  only looked at between rounds), `:480-488` (`CATCH_UP` calls in one go),
  `native/src/ui/game.rs:147-154` (`open_game` replaces the old handle).
- **Rule broken.** `ARCHITECTURE.md` → native client: "Its ends: … 20 million
  units of fuel per call (about 4 ms here; out of fuel once stops the game)",
  and Known gap 21: "A call that loops holds the browser's worker for up to
  3 s before the page ends it, where the native host stops one after about
  4 ms." `CLAUDE.md` (`native/`): "starts no more threads … than
  `docs/ARCHITECTURE.md` → 'The native client' names" ("`game` while a game
  is open"; "Games: one at a time").
- **Measured** (scratch test, `cargo test --release`, this container): one
  `game_frame` that loops on one import until its fuel runs out:

  | loop | time until stopped | fuel used |
  |---|---|---|
  | `br` alone | 24 ms | 20 000 000 |
  | `send(0, 4096)` (bucket empty after 10) | 0.87 s | 19 999 997 |
  | `log(0, 256)` | 0.48 s | 19 999 997 |
  | `finish(0, 256)` | 0.32 s | 19 999 997 |
  | `random(0, 256)` | 4.13 s | 19 999 997 |

  (Debug: 85 ms, 2.2 s, 1.8 s, 1.4 s, 6.0 s.) An import call is charged a
  few units, whatever it copies or asks of the system: `send` copies 4 KB
  before it looks at its bucket (`runtime.rs:294-300`), `random` makes a
  `getrandom` call and a `Vec` each time (`:359-360`).
- **Failure scenario.** A module whose `game_frame` calls `random(0, 256)`
  about 19 million fuel's worth and then returns `FRAME_AGAIN | FRAME_BEHIND`
  is never out of fuel, so never stopped. Each frame is 8 such calls
  (`CATCH_UP`), some 30 s of one core; then the next. The window stays
  responsive (it never waits), but the game no longer moves, nothing says
  why, and closing the panel drops the handle, whose `stop` flag
  (`table.rs:251-255`) is read only at the top of the loop: the thread runs on
  for up to ~30 s more. Opening another game meanwhile (`open_game`) starts a
  second `game` thread beside it.
- **Known gaps?** No; gap 21 says the opposite of what happens.
- **Suggested fix.** Charge imports in fuel by what they cost: in each
  import, `caller.get_fuel()` / `set_fuel(left - cost)` (or fault when
  `left < cost`), with a cost of a few hundred units a call plus about one a
  byte read, written or drawn, and a larger one for `random`; in `send`, take
  from the bucket before reading. Optionally a wall-clock check in a host call
  (fault after, say, 50 ms of a call). Correct the "about 4 ms" in both places
  (see R14-5).
- **Suggested test** (`native/crates/game/tests/hostile.rs`): for each of the
  six imports, a module that calls it in a loop until stopped; each game must
  be dead within a bound that holds for a plain loop (e.g. 10× the time of
  `a_module_that_loops_for_ever_is_stopped`). And one that spends 95 % of its
  fuel in `random` and says it is behind: a `GameHandle` dropped while it runs
  must have its thread gone within that bound.

### R14-3 — The web client's game worker queues without an end

- **Severity:** low.
- **Where:** `client/src/lib/game/thread.ts:100-104` (`handle` chains every
  command on `this.work`), `client/src/lib/game/session.svelte.ts:192-194`
  (`arrived` posts each one), `client/src/lib/app.svelte.ts:148-151`,
  `client/src/lib/server.svelte.ts:1479-1499` (drops data from someone not at
  the table, nothing else).
- **Rule broken.** The native host's end (`table.rs:28`, `QUEUE = 256`;
  `ARCHITECTURE.md` → native client: "256 inputs and messages into the game
  thread … dropped when full") and the proposal's §5.4: "a queue of 256
  between the connection and the game". `ARCHITECTURE.md` → Tables says the
  web host's other ends match the native host's ("The six imports are in
  TypeScript (`runtime.ts`) with the native host's ends but one").
- **Failure scenario.** The desktop app loads its own copy of the web client
  (`desktop/main.js:10,617`, `app://schatter`), so the server it talks to is
  not the source of its code and can be hostile. Such a server sends
  `table_data` from a seated player's key with any bytes, as fast as the
  socket goes. Each costs the worker a SHA-256 and an Ed25519 check (noble,
  in JS) before it is refused; the page keeps posting, the promise chain and
  the worker's message queue grow by up to ~4.2 kB a frame without an end,
  and the worker still says it is alive every 250 ms (the digest is
  asynchronous), so the 3 s deadline never ends it. An honest server holds
  this back (`tables` budget, `MAX_UNREAD_TO_ASK`); a hostile one does not.
- **Known gaps?** No.
- **Suggested fix.** Count what is posted to the worker and not yet handled
  (the worker can say what it took with each `alive`, or each `arrived` can
  be answered); past 256, drop as the native host does: a dropped message
  is a gap, and the game stops saying so.
- **Suggested test** (`client` vitest beside `thread.ts`): 10 000 `arrived`
  frames with bad signatures handed to a `GameSession` at once; at most 256
  are ever waiting, and the session ends with the gap's words or stays
  usable.

### R14-4 — The browser host's memory check comes after the fact

- **Severity:** low (only built-in modules run, and both declare no more than
  the native host allows).
- **Where:** `client/src/lib/game/runtime.ts:314-316`; `compile`
  (`:131-155`) checks imports and exports only.
- **Rule broken.** Proposal §5.4, "Memory: 16 MB … browser: the module's
  declared maximum is checked before instantiating".
- **Failure scenario.** A module with `(memory 2)` and no maximum calls
  `memory.grow 4000` in one call: the native host's `StoreLimits` answers
  `-1` and the game goes on (`hostile.rs:157-186` holds that); the browser
  grants 256 MB, the call finishes, and only then is the game ended. The
  two hosts compute different results for the same module (a native player
  plays on, the web one is stopped), and the page has held 256 MB meanwhile.
- **Known gaps?** Partly: gap 21 says the web client checks imports and
  exports and not instructions; it does not mention memory.
- **Suggested fix.** In `compile`, read the memory export's type
  (`WebAssembly.Module.exports` gives no limits; parse the memory section, or
  instantiate with an imported `WebAssembly.Memory({initial, maximum: 256})`
  if the games import their memory) and refuse a module whose maximum is
  missing or above 256 pages. Or write the difference into gap 21.
- **Suggested test.** `client/scripts/game.check.mjs` (or a vitest): a module
  that grows past 256 pages is refused before it runs, as the native host
  refuses one that starts with 257.

### R14-5 — What a call's fuel costs in time is said four ways

- **Severity:** info.
- **Where / what is said:**
  - `native/crates/game/src/runtime.rs:23-27`: "pool's heaviest call (400 ms
    of a break) takes about 2.5 million, some 10 ms here" (pool now does at
    most 40 ms of table a call, README);
  - `ARCHITECTURE.md` (native client): "20 million units of fuel per call
    (about 4 ms here …)"; gap 21: "the native host stops one after about 4 ms";
  - `games/pool/README.md` "Cost": 160 000 units ≈ 19 µs, i.e. 20 million ≈
    2.4 ms;
  - proposal §5.4: "out of fuel twice in a row ends the game" (the code and
    `ARCHITECTURE.md`: once).
- **Measured:** 20 million units of a tight loop took 24 ms here in a release
  build (85 ms debug); `a_module_that_loops_for_ever_is_stopped` prints its own
  time. The ratio depends on the instructions and the machine.
- **Known gaps?** No.
- **Suggested fix.** One sentence in `ARCHITECTURE.md` with the measured range
  and what it depends on; drop the stale numbers in `runtime.rs` and the
  proposal.
- **Suggested test.** None; `hostile.rs` already prints it.

### R14-6 — An invitation's channel is not the message's channel

- **Severity:** info.
- **Where:** `native/src/ui/game.rs:44-71` (`row_game`) and `join_game`
  (`:230-254`); `client/src/components/GameInvite.svelte:12`,
  `client/src/lib/game/invitation.ts:36-64`.
- **What happens.** `Invitation::read` checks the form of `channel`, and both
  clients join the table at `invitation.channel`, without comparing it with
  the channel the message is in. A member can post, signed, in `#general`
  an invitation whose table is bound to `#mods`; a moderator who presses
  "Join" sits at a table in `#mods`, and seats and watchers are then whoever
  can see `#mods`. Nothing is gained that sitting down at `#mods` directly
  would not give, but the person is not where the invitation seemed to be.
- **Known gaps?** No.
- **Suggested fix.** Offer an invitation only where `invitation.channel` is the
  message's channel (both clients).
- **Suggested test.** `native/src/play.rs` tests and `invitation.ts` tests: an
  invitation read from a message in another channel offers nothing.

### R14-7 — Any seated player can stop a game by naming a wrong hash

- **Severity:** info (by design: "a difference stops the game").
- **Where:** `games/pool/src/game.rs:461-470` + `compare` (`:474-483`);
  `games/schrottdrift/src/game.rs:322-330` + `compare` (`:420-431`).
- **What happens.** A `settled` message with any hash, for any shot or turn up
  to the current one, stops the game for every client ("your games differ").
  It is the same as getting up from the table, which is always possible, but
  it reads as a fault of the game rather than as a player leaving; and with
  more than two players in Schrottdrift, one player ends it for all.
- **Known gaps?** Gap 21 and `games/schrottdrift/README.md` say what a changed
  client can do to a match; this case is not among them.
- **Suggested fix.** Say so in the Schrottdrift README's list and in gap 21; the
  message could name the seat whose hash differs.
- **Suggested test.** None needed beyond `games_that_differ_stop`.

## 3. Sandbox and trust model: as implemented vs as documented

**Which code runs.** As documented (`ARCHITECTURE.md` → Tables; proposal §5.6
"First"), and as implemented: only modules built into the client run.
Native: `play::GAMES` holds `schatter_game::POOL` / `SCHROTTDRIFT`
(`include_bytes!`); an invitation is offered only when its name, SHA-256 and
seat count match a built-in game (`play.rs:380-385`), and only when its
author's signature checks (`ui/game.rs:44-47`). Web: modules are files of the
client build (`session.svelte.ts:19-20`); the desktop app serves that build
itself (`app://schatter`), a browser takes it from the server it talks to
(which then can run anything anyway, as `ARCHITECTURE.md` says). **No server
and no peer can make either client run a module of its choosing.** "Games
anyone posts" (proposal §5.6 "Later") is not built.

**What a module can reach** (native): six imports, module `schatter`, exact
types (`check_imports`, `runtime.rs:600-619`); no floats, no start function,
one memory, eager compilation, no SIMD/threads/memory64 (`config`,
`:200-222`); 2 MB module, 16 MB memory, one table of 10 000 elements, one
instance; recursion depth 4096. It sees: its own seat number, input of its
own panel, messages already checked (seat, signature, number), 256 bytes of
randomness at a time, a frame clock. It cannot see the identity, the
connection, files or other channels; it never signs (`seal.rs`: the host signs
`schatter-game-v1` over server, table, module hash, number and SHA-256 of the
bytes). Everything it returns is checked (`read`, `shapes::read`,
`printable`, view ≤ 4096², `Sound::asked`). Matches the documentation, with
the exception of R14-2 (time) and R14-5 (the numbers).

**Web host.** Same imports and ends, but: no float/instruction check (gap 21
says so), memory checked after a call (R14-4), a 3 s deadline in place of
fuel (gap 21), and no end on its queue (R14-3).

**What arrives from other players.** Checked by the host before the game sees
it: seat (first N of the server's `users`, gap 21), Ed25519 over a string that
names server/table/module, per-sender numbers without gaps or repeats; a gap
stops the game. Both games then hold every command to the rules: Pool takes a
shot only from the seat whose turn it is, with the shot's number and the hash
of the table it was aimed at, and clamps power (`physics.rs:313`) and spin
(`:324`); Schrottdrift checks turn, seat, fighter, action, item, ranges and
clamps power (`world.rs:839,883`), walk length (`:2074`) and a place
(`game.rs:359-360`); anything else changes nothing. Both are lockstep in
integers with a state hash compared after every shot/turn. The cheats that
remain (an aiming aid, ending another's turn early in Schrottdrift, choosing
the last seed bytes, seeing crate contents, stopping a game, R14-7) are in the
READMEs and gap 21.

**Server.** Holds tables to the rules: every field checked (id by `valid_id`,
data length before decoding, canonical base64), ends everywhere (16 seats, 4
tables a member, 1024 a server, 4096 bytes), authority from the database at
every join and send (`may see the channel` again at each `table_send`,
`tables_reconcile` after access changes, off on disconnect and `close_user`),
budgets per member (`tables` 20/10 s⁻¹, `table_bytes` 32 kB/8 kB s⁻¹),
nothing told for a repeat join or a leave from a table one is not at, and a
connection that does not read misses data instead of being cut off. One
refusal leak remains (R14-1).

## 4. Missing tests

- `server/tests/protocol.rs`: a table id in use at a hidden channel vs an
  unused one, joined at a visible channel (R14-1).
- `native/crates/game/tests/hostile.rs`: each import called in a loop is
  stopped within the time a plain loop is (R14-2); a dropped `GameHandle`'s
  thread ends within that time even while the module says it is behind
  (R14-2); a module that calls `send`/`draw` from `game_inbox`, `game_abi` or
  `game_view` (what it collects there is passed on with the next call's
  output, `runtime.rs:480-496,570-578`; harmless, untested).
- Web client: a flood of `arrived` frames is held to 256 (R14-3); a module that
  grows past 256 pages is refused before it runs (R14-4); a module with a
  float instruction or a start function is refused (gap 21 says it is not; a
  test would pin it if it is ever added).
- `games/pool`: a noise test like Schrottdrift's
  `noise_from_a_seat_never_breaks_a_game` (random bytes of every length from
  every seat, a seat out of range, `i32::MIN`); `messages_that_are_wrong_change_nothing`
  covers chosen cases only.
- Both games: a `settled` for a shot/turn still to come, then a matching one
  when it comes (stored ahead in `theirs`; compared later).
- Invitations whose `channel` is not the message's (R14-6).

## 5. Checked and upheld

- **No remote code** (§3): native and web run only built-in modules, chosen by
  name, SHA-256 and seats, from signed invitations whose every field is held
  to a form (`play.rs:358-376`, `invitation.ts:36-64`).
- **Imports**: exact module, names and types; anything else is refused before
  instantiation with a name shortened to 64 characters and stripped of control
  characters (`runtime.rs:600-619`; `hostile.rs` `modules_that_are_not_games_are_not_run`).
- **Memory, pointers, lengths**: every read is `checked_add` and `get`;
  negative `i32` refused; `game_inbox` must leave 4096 bytes of room
  (`runtime.rs:235-255,579-589`); `random` writes through `memory.write`.
- **Fuel and traps**: fresh fuel for every export; trap, out of fuel, stack
  overflow → the game is dead, says why, and costs nothing more
  (`hostile.rs` `frame_kills`). `CATCH_UP = 8` bounds the calls in one go
  (`a_module_that_always_says_it_is_behind…`).
- **Shapes**: whole list refused if it does not read; counts (10 000), bytes
  (1 MB a frame), points (64), text (512 bytes / 128 chars) held; numbers
  clamped (`REACH = 2^14`, `MAX_SIZE = 2^13`).
- **Rates**: messages 10/10 s⁻¹, logs 5/5 s⁻¹, sounds 16/60 s⁻¹, all on wall
  time; sounds only from seat 0's game at one window.
- **Seal**: host-built signed string with its own prefix, never the game's;
  numbers per sender; replay at another table/server/module fails the
  signature (`seal.rs` tests); `Inlet::deliver` refuses oversize data and a
  `from` over 128 bytes; a full queue becomes a gap and stops the game
  (documented in gap 21).
- **Determinism**: `floats(false)`, `deterministic` feature, eager compilation;
  both games integer-only with `overflow-checks = false` in release (wrapping,
  so the same everywhere), fixed step and order, `now_ms` only paces;
  `games/*/build.sh --check` holds reproducible bytes. Hash comparison after
  every shot/turn.
- **Games against impossible moves**: Pool (seat, turn, shot number, aimed-at
  hash; power and spin clamped; queue of `QUEUE` then `Overrun` stops).
  Schrottdrift (stage, length per kind, turn, seat, fighter of the team and not
  yet moved, action < items, item charges in `can`, clamps; 48 queued then
  stop; `noise_from_a_seat_never_breaks_a_game`). A panic in either is a trap,
  which the host turns into a stopped game, the same on every client.
- **Native threads and queues**: one `game` thread; input/messages 256, events
  64 with the end kept aside (`Ending`); the window never waits.
- **Core** bounds `table` (≤ 16 users, valid keys, no duplicates) and
  `table_data` before `native/` sees them (`core/tests/hostile.rs` 818-930).
- **Server**: everything listed at the end of §3; the table tests in
  `protocol.rs` (7657-8300) break each rule (off by default and by a signed
  action, a channel that becomes hidden, 16 seats and 4 tables, budgets shared
  across connections, a connection that does not read).
- **Voice gate** (`native/crates/gate`): a frame of another length is refused
  and changes nothing; NaN/∞ become silence; values held to −1..1; RNNoise
  output that is not finite resets it; settings unpack from any `u32`;
  nothing is allocated after the first frame (`tests/alloc.rs`); reads nothing
  from a server. All its tests pass.

## 6. Open questions

1. Should table ids be per channel (R14-1)? It closes the leak and removes a
   way for one member to block an id at every channel, at the cost of a
   change to `tables.rs` and the frames' meaning.
2. Before modules from files (proposal §5.6 "Later") are built, should the
   native host get a wall-clock end per call as well as fuel (R14-2), and the
   web host a check of instructions and memory before it runs a module (gap 21,
   R14-4)? Today both rest on "only our own modules run".
3. Gap 21 says the tables' frames add to gap 12 at 10 frames a second per
   member; with `MAX_SEATS = 16` and 8 kB/s, one member's sends become up to
   128 kB/s out. Is that the intended per-member cost, given that the `relay`
   budget for ephemeral messages counts each recipient and `table_bytes` does
   not?
4. Should a Schrottdrift player be able to end another's turn at once (`C_END`
   from any seat, `world.rs:2036-2043`), rather than only after the 30 s the
   README names? The README says the clock is unchecked; the rule could at
   least refuse an `end` from another seat before the turn's 20 s have passed by
   the frames counted, which is deterministic.
5. Not reviewed in depth: the 2 500 lines of `games/schrottdrift/src/world.rs`
   beyond `apply`/`act` and the arithmetic of every ability; a fuzz of `apply`
   with random commands against an arena (both clients compute the same, so a
   wrong result is shared, but a trap ends the match for all).
