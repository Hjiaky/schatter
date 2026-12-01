# fix-14: tests for checks that exist, and the fuzzers

Branch `claude/fix-14-tests`. No production code was changed: only
`server/tests/protocol.rs`, the new crates `fuzz/`, `fuzz-core/`,
`fuzz-markup/`, `attack/`, and this file. Nothing here changes the protocol.

The new tests are in `server/tests/protocol.rs`, in the block
`// fix-14: tests` (`mod fix14`, at the end of the file). Each was seen to
fail with the check it guards taken out of `server/src/ws.rs` (see
"Mutation pass" below, where every mutant is listed with the test that
caught it). Outside that block, `protocol.rs` was changed in five places,
each marked `fix-14`: `expect_no`, the crowd fuzzer (`Known`, `some_frame`,
tables switched on in the crowd test), `a_member_can_only_connect_so_often`,
`a_connection_that_says_nothing_is_closed_soon` and
`what_was_checked_still_holds_when_it_is_done`.

## Findings (docs/review/08-server-tests.md)

| ID | Status | Test |
|---|---|---|
| R08-2 | fixed | `fix14::what_a_member_asks_for_has_an_end`: 50 ids answered and 51 refused, for both `members_get` and `messages_get`; `history` with `limit` 1000 and 2^32-1 over 120 messages gives 50 and `more`; `audit_get` over 150 entries gives 100 and `more`. Catches mutants A, B, E, F |
| R08-3 | fixed | `fix14::a_timeout_holds_for_everything_that_takes_part`: `edit`, `react`, `dm_open`, `set_avatar`, `sound_add`, `sound_update`, `screen_start` each pass the check before the timeout and get `timed_out` during it; `set_icon` the same for an owner whose `muted_until` is set in the database. Catches I, J, K, L, M, O, R and `sound_update` (x3) |
| R08-4 | fixed | `fix14::every_budget_runs_out_and_a_new_connection_brings_none_back`: for `reactions`, `new_dms`, `profile` (`set_name`, `set_avatar`), `prefs` (`notify_set`, `block`, `dm_policy`), `cases` (`case_open`), `voice` (`voice_join`, `screen_start`), `voice_signal` (`screen_watch`), `reads` (`reactions_get`, `history`) and `actions` (`act`, `delete`), each on a member of its own: frames are sent until one is `rate_limited`, then a new connection of the same member is refused again. It does not depend on the sizes of the budgets (it stops at the first refusal, up to 400 frames), so fix-01's new numbers need no change here. It also checks that the `rate_limited` of `voice_join` carries `ref: "voice_join"`. Catches N, T, U, X, Y, Z, AA, AB, AC and x1, x4..x8 |
| R08-5 | fixed | `fix14::an_offer_or_an_answer_too_large_is_refused_by_name`: a real Chrome offer padded past 32 kB gets `bad_request` with `ref: "voice_join"`, and nobody is told of a join; a 129 kB `voice_sdp` gets `bad_request` before and during a call, and the call stays up. Catches C, D |
| R08-6 | fixed | `a_crowd_of_broken_clients_breaks_nothing` now also sends `eph` (signed, with and without files, spoiled `ttl`), `eph_piece` (`at` and `file` up to `u64::MAX`/`u32::MAX`, non-canonical and invalid base64), `eph_cancel`, `table_join`, `table_leave` and `table_send`. Each member uses one ephemeral id of its own, so pieces and cancels often name a live transfer (in the default seed 185 `eph_end` and 44 `table` frames come back). Tables are switched on in the crowd server |
| R08-7 | fixed | `fix14::times_ids_and_policies_are_checked_on_every_request`: `edit` and `poke` at ts -1, 8.64e15+1 and 2^53+1 get `bad_request`; an honest edit passes. Catches Q |
| R08-8 | fixed | same test: `member_info` from a member is `forbidden`, from the owner answered. Catches V |
| R08-9 | fixed | `fix14::asking_and_never_reading_keeps_little`: a member asks for 30 pages of about 1.5 MB without reading, more slowly than `reads` refills. Some are refused `rate_limited`, every request is answered, and the connection stays open (without the check the server reaches the 8 MB backlog and closes it). Catches x2 |
| R08-10 | fixed | same test as R08-7: `dm_policy` "friends" and "" get `bad_request` and the stored policy stays "nobody"; `block` of oneself gets `bad_request` and nothing is stored. Catches G, H |
| R08-13 | fixed | `expect_no` still waits 300 ms, then sends a frame no server takes and fails if a frame of the type arrives before its answer. "Nothing came" now also means "nothing came before the server answered a later request", and the wait grows with the machine's load. All 96 callers pass unchanged |
| R08-14 | fixed | `a_member_can_only_connect_so_often`: the upper bound now grows by one for each 2 s the loop took (the `logins` refill), so a slow machine no longer fails it. `a_connection_that_says_nothing_is_closed_soon`: from 8..15 s to 8..30 s, still well short of the 60 s idle limit it is told apart from. `what_was_checked_still_holds_when_it_is_done`: the fixed `sleep(300)` is replaced by waiting for the answer to each of the six bans. Before, the database checks could pass without testing anything if the bans had not been done yet. The `sleep(600)` in the relay test was left: it waits for the `messages` budget to refill, and a slower machine only refills more |
| R08-15 | fixed | `fix14::what_is_hidden_is_refused_in_the_words_of_what_is_absent`: `history`, `messages_get`, `read`, `notify_set`, `files_list`, `react`, `edit`, `delete` on a hidden channel and on a channel that does not exist give the same code, message and `ref`. So do `reactions_get` for a hidden message and a missing one, and `history … around` them. The older tests' assertions (`protocol.rs` around 1714) were left as they are |
| R08-16 | left as a note | The `case_wear` hex check (mutant P) still survives. A malformed id gets the same `not_found` from the database, so no protocol test can see the check. Pinning it needs a unit test in `server/src/ws.rs`, which is production code and outside this scope. Proposed for whoever next touches `ws.rs`: a `#[test]` that the id check refuses a non-hex id without a database |

Not in this scope, left for their owners: R08-1 and R08-11 (theme C, no-op
broadcasts), R08-12 (the voice rules are tested in `voice.rs`, not in
`rtc.rs`).

## Mutation pass

This is the reviewer's method from section 4 of 08-server-tests.md, with
each mutant applied alone (not in batches) to `server/src/ws.rs` at this
branch's head, then `cargo test -p schatter-server --lib --test protocol`.
The script ran in a separate worktree.

**Reviewer's 29 mutants: 28 caught, 1 survived (P, by design: R08-16).**
Before this branch: 2 caught, 27 survived.

| Mutant | Result | Failing test |
|---|---|---|
| A members_get cap | caught | `fix14::what_a_member_asks_for_has_an_end` |
| B messages_get cap | caught | same |
| C voice_join SDP size | caught | `fix14::an_offer_or_an_answer_too_large_is_refused_by_name` |
| D voice_sdp size | caught | same |
| E audit_get limit | caught | `fix14::what_a_member_asks_for_has_an_end` |
| F history limit | caught | same |
| G dm_policy unknown → open | caught | `fix14::times_ids_and_policies_are_checked_on_every_request` |
| H block of oneself | caught | same |
| I set_avatar without `active` | caught | `fix14::a_timeout_holds_for_everything_that_takes_part` |
| J set_icon without `active` | caught | same |
| K dm_open without `active` | caught | same |
| L edit without `active` | caught | same |
| M react without `active` | caught | same |
| N reactions_get without `read()` | caught | `fix14::every_budget_runs_out_and_a_new_connection_brings_none_back` |
| O sound_add without `active` | caught | `fix14::a_timeout_holds_for_everything_that_takes_part` |
| P case_wear hex check | **survived** | (R08-16) |
| Q edit without `check_ts` | caught | `fix14::times_ids_and_policies_are_checked_on_every_request` |
| R screen_start without `active` | caught | `fix14::a_timeout_holds_for_everything_that_takes_part` |
| T notify_set without `prefs` | caught | `fix14::every_budget_runs_out_…` |
| U set_name without `profile` | caught | same |
| V member_info without role | caught | `fix14::times_ids_and_policies_are_checked_on_every_request` |
| W bans_get without role | caught | `moderators_act_only_on_those_below_them` (as before) |
| X set_avatar without `profile` | caught | `fix14::every_budget_runs_out_…` |
| Y screen_watch without `voice_signal` | caught | same |
| Z case_open without `cases` | caught | same |
| AA dm_open without `new_dms` | caught | same |
| AB react without `reactions` | caught | same |
| AC voice_join without `voice` | caught | same |
| control: set_card broadcast unconditional | caught | `the_picture_behind_a_card_is_checked_and_told_only_when_it_changes` |

Eight more mutants for the checks these tests are about were all caught:
`read()` without the `reads` budget (x1) and without the backlog refusal
(x2), `sound_update` without `active` (x3), `act` and `delete` without
`actions` (x4, x5), `block` and `dm_policy` without `prefs` (x6, x7),
`screen_start` without `voice` (x8).

Every mutant failed only the test written for it. Across 36 runs of the
suite, no test failed that had not been mutated against, so the new tests
showed no flakiness.

## Fuzzers and the attack harness

Brought in as they were run, from the review branches: `fuzz/` (21),
`fuzz-core/` (22), `fuzz-markup/` (23), `attack/` (24). Each is its own
crate with its own `[workspace]` and `Cargo.lock`, outside the repository's
workspace. `cargo test --workspace` neither builds them nor needs nightly.
Each has a README on how to run it (`fuzz-core/README.md` and
`attack/README.md` are new). Small changes: `attack/.gitignore` ignores
`target/`, and `fuzz-markup/run-all.sh` makes its `logs/` directory.

Checked against this branch's head (which has main's code):

- `cargo check --all-targets --locked` (stable) passes in `fuzz/`,
  `fuzz-core/`, `fuzz-markup/rust` (also with `--features fuzz`) and
  `attack/`; `attack` also builds `--release`.
- With nightly and cargo-fuzz 0.13.2: `fuzz` `client_frame` ran 30 s and
  `session` 60 s (6711 runs); `fuzz-core` `frame_parse` 30 s (1.57 M runs)
  and `state_seq` 30 s; `fuzz-markup` `markup_parse` 30 s (306 k runs).
  None found anything.
- `fuzz-markup/rust`'s `cargo test --release --test repro` passes (4).
  These tests assert the behaviour the review found (R23-1, -3, -4, -5..8),
  so a fix to markup will make them fail. They document the findings and
  should not gate CI.
- The attack scenarios themselves (about 75 minutes) were not run again.

### For fix-13 (CI)

A job that keeps them building, on stable, needs no nightly and takes a few
minutes:

```sh
(cd fuzz && cargo check --locked --all-targets)
(cd fuzz-core && cargo check --locked --all-targets)
(cd fuzz-markup/rust && cargo check --locked --all-targets --features fuzz)
(cd attack && cargo check --locked)
```

An optional nightly job (or a scheduled one) that also runs them briefly:

```sh
rustup toolchain install nightly && cargo install cargo-fuzz --locked
(cd fuzz && cargo +nightly fuzz build -O -a --sanitizer none && ./run.sh session 300 && ./run.sh http 300)
(cd fuzz-core && cargo +nightly fuzz run --fuzz-dir . -O frame_parse -- -max_total_time=300)
```

A finding leaves a file under `fuzz/artifacts/<target>/`. With `-jobs`,
libFuzzer's exit code is not reliable, so the job should fail if that
directory holds anything.

## Check results

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets`: no warnings.
- `cargo test --workspace`: all pass (protocol 116, up from 109; unit 93;
  rtc 2; core 23 + 5 + 16 + 10 + 2). In one run `core/tests/voice.rs`
  `a_pause_arrives_as_a_pause` failed its 15 s deadline ("only N frames
  arrived") while fuzz builds were loading the machine. It passed alone and
  in the next full run. This branch does not touch it, but it is a
  wall-clock window of the kind R08-14 is about.
- Client checks, `e2e/smoke.mjs`, `e2e/older.mjs`: not run. No client or
  server behaviour changed. The coordinator reports both e2e scripts fail
  on main at the `member-…` locator (fix-09).
- native block: not run. Nothing under `native/`, `core/` or `proto/` changed.

## Doc changes needed

- `docs/testing.md`: the protocol test count (109 → 116 on this branch,
  plus other sessions'). A line that `server/tests/protocol.rs` → `mod fix14`
  holds the tests for limits, timeouts, budgets and SDP sizes. That
  `expect_no` waits 300 ms and then for the answer to a later request of its
  own. A section "Fuzzing and attack" naming `fuzz/`, `fuzz-core/`,
  `fuzz-markup/` and `attack/`, each its own workspace, with "see its
  README". Wording: *"The fuzz targets of the December 2026 review live in
  `fuzz/` (server), `fuzz-core/` (core) and `fuzz-markup/` (markup in both
  clients); `attack/` runs hostile clients against a real server. Each is
  a crate of its own, outside the workspace, and needs nightly and
  cargo-fuzz to run; see its README."*
- `docs/ARCHITECTURE.md` → "Clients are not trusted", the paragraph on the
  crowd fuzzer (if it lists what the fuzzer sends): add *"ephemeral
  messages and their pieces, and tables"*.
- `docs/review/README.md` → "Fix first" row 8: *"27 of 29 `ws.rs` mutants
  survive"* → *"1 of 29 `ws.rs` mutants survives (the `case_wear` id
  check, which no protocol test can see; R08-16)"*. Row 8 stays open for
  the CI part (fix-13).
- `CLAUDE.md` → Checks: optionally, after the native block, *"`fuzz/`,
  `fuzz-core/`, `fuzz-markup/`, `attack/`: their own workspaces; `cargo
  check --locked` in each after a change to `server/`, `core/` or
  `proto/`."*
- Known gaps: nothing new.
