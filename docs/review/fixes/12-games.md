# fix-12: the game hosts, both clients

Branch `claude/fix-12-games`. Findings from `docs/review/14-games.md` (R14-2,
R14-4, R14-5, R14-6, R14-7) and the client side of R11-9
(`docs/review/11-signing.md`). Every new test sits in a block marked
`fix-12: games`; each was checked to fail with its fix taken out (the
mutants are named below).

## Status per finding

### R14-2 — the imports' work is not paid for in fuel — fixed

- **Native** (`native/crates/game/src/runtime.rs`, `table.rs`), commit
  "game host: imports pay for their work in fuel; a closed game ends within
  a call".
  - Every import takes fuel before it does its work: `ends::IMPORT` (1 000)
    a call, plus `ends::IMPORT_BYTE` (4) for each byte it reads, writes or
    draws (as the module asks, held to that import's end), and
    `ends::RANDOM_CALL` (5 000) more for `random`. What does not have the
    fuel left is out of fuel, as if it had spent it in instructions: "it
    worked too long without answering". The costs depend only on the
    arguments, so they are the same at every client.
  - Measured (release, this container), one frame call looping on one
    import until stopped: draw 1.6 ms, send 0.3 ms, log 1.4 ms, finish
    1.0 ms, random 3.5 ms, sound 1.9 ms, against 28 ms for a plain loop
    (before: random 4.1 s, send 0.87 s, log 0.48 s, finish 0.32 s).
  - Per-call work: each import's own work was already capped (4 kB, 256
    bytes, 1 MB of shapes a frame); with the charge a call's imports
    together are capped by its fuel. No wall-clock end was added: it would
    stop a game on a slow machine that a fast one plays on.
  - A closed game's thread: `Game::halt_on` hands the game the thread's
    stop flag. Once set, the call that runs ends at its next import, no
    other call is made (the game is dead, "The game was closed."), and the
    thread looks at the flag before each command and after each round
    without telling the window anything. A closed game's thread now ends
    within one call (measured 3–26 ms, a call ~14–30 ms); before, it ran
    through every queued message and the round's catch-up frames.
    `Inlet::closed` says whether the thread is gone (used by
    `GameHandle::running` and the test).
  - Pool and Schrottdrift stay far inside a call's fuel with the charge:
    pool's dearest frame 6.4–6.6 M, Schrottdrift's 2.6–5.1 M, of 20 M
    (their own tests hold both to half).
  - Tests (`native/crates/game/tests/hostile.rs`):
    `an_import_called_in_a_loop_is_stopped_as_soon_as_a_plain_loop` (all
    six imports; mutant: `charge` a no-op → draw takes 1.5 s, fails),
    `what_an_import_costs_goes_by_what_it_handles`,
    `a_closed_game_ends_its_thread_within_a_call` (200 queued messages that
    each take 90 % of a call's fuel, frames that say they are behind;
    mutant: no `halt_on` and no stop check between commands → the thread
    runs on, fails).
- **Web** (`client/src/lib/game/runtime.ts`), commit "web game host: imports
  counted in fuel, memory held before it runs". The browser has no fuel,
  but the imports' work is counted in the native host's units with the same
  costs (`ENDS.FUEL`, `IMPORT`, `IMPORT_BYTE`, `RANDOM_CALL`), and a call
  whose imports alone come to more than 20 M is stopped inside the call
  (the import throws) with the native host's words. A module that catches
  the throw (exception handling) is stopped after the call all the same.
  Instructions between imports are still bounded only by the worker's 3 s
  deadline (Known gap 21 already says so). A closed game's worker is
  terminated (`session.svelte.ts` `close`), so nothing was needed there.
  Tests (`client/scripts/game.check.mjs`, fix-12 block): 100 000 calls of
  `random`, `log`, `send` are stopped; the system is asked for randomness
  exactly `FUEL / (RANDOM_CALL + IMPORT + 256·IMPORT_BYTE)` times
  (mutants: no charge → "not stopped after 100000 calls"; no throw inside
  the call → asked 100 000 times).

### R14-4 — the browser host checks memory only after a call — fixed

`client/src/lib/game/runtime.ts` `limitMemory`, called by `compile` before
the browser compiles the module. It reads the memory section and:

- refuses more than one memory, a shared or 64-bit memory (flags other
  than 0 and 1), and a memory that starts above 256 pages ("The game cannot
  be run: it asks for more memory than a game gets.");
- sets the declared maximum to at most 256 pages (the module's own when
  smaller), by rewriting the section in the bytes handed to the browser.
  The module's hash is still taken over the bytes as they came.

So `memory.grow` past 16 MB answers -1 in the browser as wasmi's
`StoreLimits` answers it natively, and the game goes on in both; the check
after a call stays as a second line. Tests (`game.check.mjs`, fix-12
block): with no maximum, a maximum of 2048 or of 256, growing to 256 pages
works and one more answers -1 with the game alive; 4000 at once answers
-1; a smaller maximum is kept; 257 pages to start with and a shared memory
are refused. Mutant: `limitMemory` skipped → "it took too much memory",
fails.

### R14-5 — the cost of 20 M fuel is stated four ways — fixed in code, docs below

Measured once, release build, this container:

- a tight loop (`(loop br)`): 20 M units in 24–28 ms (debug ~65–90 ms);
- pool's code: a whole full-power break, 336 M units, in 131 ms, about
  0.4 ns a unit, so 20 M of pool's code is about 8 ms; its dearest frame
  takes 6.4 M;
- Schrottdrift's dearest frame: 5.1 M.

Changed: the comment on `ends::FUEL` in `native/crates/game/src/runtime.rs`
(it said pool's heaviest call took 2.5 M, ~10 ms) and the "Cost" section of
`games/pool/README.md` (it said 19 µs for 160 000 units). No test: the
figures depend on the machine; `hostile.rs`
`a_module_that_loops_for_ever_is_stopped` and `pool.rs`
`what_a_shot_costs` print them.

### R14-6 — an invitation's channel is not the message's — fixed

Both clients offer an invitation only when its `channel` is the channel of
the message that carries it:

- native: `play::Invitation::read_in(meta, channel)`, used by
  `ui/game.rs` `row_game` (which `join_game` and `join_newest_game` take
  from). Test: `play::tests::an_invitation_is_one_only_in_its_own_channel`.
- web: `invitationIn(meta, channel)` in `client/src/lib/game/invitation.ts`,
  used by `GameInvite.svelte` and by `GameMenu.svelte` ("join the newest
  invitation" — the other way to join from a message, one line changed).
  Test: `game.check.mjs` fix-12 block (mutant: channel not compared →
  fails).

Not a protocol change: honest clients always posted the invitation in the
channel of its table.

### R14-7 — any seated player can stop a game with a wrong hash — documented

Conservative option, as the brief says: documented, behaviour unchanged.
`games/schrottdrift/README.md` (the list of what a changed client can do)
and `games/pool/README.md` (under "The state hash") now say it. Making it
cost only the claimant would need the games to tell a lying seat from a
real divergence, which a lockstep game with one hash per seat cannot do
with two players. No test (nothing changed; `games_that_differ_stop`
already holds the behaviour).

### R11-9 (client side) — a replay at a reused table id — left open

The seal (`schatter-game-v1`, `schatter_proto::game_payload`: server,
table, module, number, data hash) has nothing fresh per game, and counters
start at 1 at every `Checker`. Closing it needs a value every seated client
agrees on and that is new for each game at an id; the clients cannot make
one without a round of their own (the table's ids are chosen by the
inviter and a later join of the same invitation reuses it on purpose).

fix-05 (`claude/fix-05-server-db-tables`) keys tables by `(channel, id)`
and hands out no server value; it leaves R11-9 to the clients and proposes
a nonce the inviter draws and puts in the invitation. That would not close
it: a new invitation already names a fresh 128-bit random table id, so an
invitation nonce adds nothing there; and the one case where an id is used
again — joining the same invitation after its table emptied — would bring
the same nonce along, since every joiner reads it from the same signed
message. Nor would a server nonce help against the attacker of R11-9,
which is the server itself.

What closes it is something fresh that the seated players make at the
start of each game: each seat's first message carries 16 random bytes,
and every later seal names all of them (a `schatter-game-v2` payload with
that value after `table`, in `proto/`, `seal.ts` and `seal.rs`). It is a
change to the games' protocol that both clients and every game module
must make at once (an older client at the table would refuse the new
seals), so it needs its own version step and the protocol owner's
decision. Left open, the conservative option. Note that with fix-05's
`(channel, id)` keys the same id can now name two live tables in two
channels at once, and the payload does not name the channel: a hostile
server could replay between them too. The wording below covers both.

Proposed Known-gaps wording (in gap 21, after the sentence on seats):
"A game's messages are signed for the server, the table's id and the
module, not for the one game or its channel: a hostile server that kept
an earlier game's messages can replay them, in their senders' names, at
a game at the same table id with the same module, later or in another
channel (R11-9). An honest server cannot be made to, as it sets `from`
itself."

## Protocol changes

None. The import costs and the memory limit are host rules, applied
alike by both hosts; the invitation check is a client rule.

## Doc changes needed

1. `docs/ARCHITECTURE.md` → "The native client" (around line 1002), the
   ends of a game: replace "20 million units of fuel per call (about 4 ms
   here; out of fuel once stops the game)" with "20 million units of fuel
   per call (out of fuel once stops the game; what that is in time depends
   on the code and the machine: some 8 ms of pool's code, 25 ms of a tight
   loop, in a release build where it was measured), imports paid for in
   it (1 000 a call, 4 a byte they handle, 5 000 more for `random`, so that
   no loop of imports outlasts one of instructions)". After the sentence on
   the `game` thread, add: "A game that is closed ends at its next import
   and is called no more: its thread ends within a call."
2. `docs/ARCHITECTURE.md` → Known gaps, gap 21 (around line 1498): replace
   "A call that loops holds the browser's worker for up to 3 s before the
   page ends it, where the native host stops one after about 4 ms." with
   "A call that loops holds the browser's worker for up to 3 s before the
   page ends it, where the native host stops one after its 20 million
   units of fuel (some 8 to 25 ms); the browser counts what the imports do
   in the same units and stops a call whose imports come to more, but it
   cannot count instructions." Add to the same gap: "Any seated player can
   stop a game for everyone at any moment by saying a wrong state hash;
   every client then says the games differ, as for a real difference
   (R14-7)." and, while R11-9 is open, the sentence proposed under R11-9
   above.
3. `docs/ARCHITECTURE.md` → "Tables", the web client's host (around line
   424): after "...and the game with it." add: "What the imports do is
   counted in the native host's fuel all the same, and a call whose
   imports come to more than 20 million is stopped. Memory is held before
   the module runs: one memory, at most 256 pages to start with, its
   maximum set to 256 pages, so that `memory.grow` answers as the native
   host's limits do."
4. `docs/ARCHITECTURE.md` → "Tables" (invitations): "An invitation is
   offered only in the channel of its table: one in a message of another
   channel shows its text and no way to join."
5. `docs/design/games-proposal.md`: line 42, "a call may take 20 million
   (about 4 ms)" → "a call may take 20 million (some 8 ms of pool's code,
   25 ms of a tight loop, release)"; and "about 28 µs" for the 130 000
   units of the dearest millisecond in the same sentence → "about 50 µs"
   (0.4 ns a unit: 336 M units of a whole break in 131 ms). §5.4 table, line
   466: "out of fuel twice in a row ends the game" → "out of fuel once ends
   the game; imports are paid for in fuel"; line 465: "browser: the
   module's declared maximum is checked before instantiating" → "browser:
   checked before instantiating, the maximum set to 256 pages".
6. `docs/testing.md`, where it lists the game host's tests: add
   `hostile.rs` `an_import_called_in_a_loop_is_stopped_as_soon_as_a_plain_loop`,
   `what_an_import_costs_goes_by_what_it_handles`,
   `a_closed_game_ends_its_thread_within_a_call`, `play.rs`
   `an_invitation_is_one_only_in_its_own_channel`, and the fix-12 block of
   `client/scripts/game.check.mjs` (import costs, memory, invitations).

## Check results

- `native/`: `cargo fmt --all` clean; `cargo clippy --workspace
  --all-targets` no warnings; `cargo test --workspace --no-fail-fast`: all
  pass but `ui::i18n::tests::every_key_the_window_asks_for_is_there`
  (known, fix-09's). `schatter-game` in release too (hostile 18, pool 5,
  schrottdrift 4).
- `native/e2e.sh`: `the_program_from_the_outside` (plays pool through the
  game host) passes; `look.rs` fails on "a game from the button" (known,
  fix-09's). `native/interop.sh` fails on `member-<id>` (known, fix-09's).
- `games/pool` `cargo test --release`: 31 passed; `games/schrottdrift`: 22.
- `pnpm --dir client check`: 0 errors, 0 warnings. `pnpm --dir client
  test`: every script passes; `retry.check.mjs` prints "retry: ok" and then
  never exits, the same on the base commit 0c66423 (not touched here).
- `e2e/smoke.mjs` and `e2e/older.mjs` fail at a `member-<id>` click
  (smoke after "a channel restricted to a group disappears for everyone
  else", older after "a message offers no reply..."), identically on the
  base commit. Smoke's game steps come after that point, so they did not
  run; the invitation, import and memory rules are covered by
  `game.check.mjs` instead.
