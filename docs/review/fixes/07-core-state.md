# fix-07: the core's state, voice and ephemeral messages

Branch `claude/fix-07-core-state`. Findings of `docs/review/10-core-state.md`,
`22-fuzz-core.md`, `19-docs.md` (R19-3) and `verify-03-core-verify.md`
(R10-8, R10-9).

Every test below was checked against its fix reverted (one mutant per
bound or rule, applied one at a time), and fails then. New tests sit in blocks marked
`fix-07`: `mod fix07` at the end of `core/tests/hostile.rs`, the
`fix07_*` tests and the `fix-07` lines at the end of the frame list in
`core/tests/damaged.rs`, and `it_is_shown_until_its_signed_time_is_up_and_taken_once`
in `core/src/ephemeral.rs`.

## Status per finding

| ID | Status | Commit | Tests |
|---|---|---|---|
| R10-1, R22-1 | fixed | 97a7237, 1941049 | `hostile.rs` `fix07::a_message_larger_than_any_server_sends_is_not_kept`, `fix07::a_log_and_all_logs_have_an_end_in_bytes` (the basis is `repro log-bytes` of `fuzz-core`), `fix07::a_log_read_backwards_lets_the_newest_go_and_says_so`, `fix07::members_and_voice_have_an_end_in_bytes`; `damaged.rs` `too_large()` and `within_bounds()` |
| R10-3, R19-3, R22-2 | fixed | 97a7237 | `fix07::the_reactions_a_message_brings_have_an_end`; the reactions line of `damaged.rs` |
| R22-3 | fixed | 97a7237 | `fix07::a_purge_and_a_ready_cost_no_more_than_the_logs_they_read` (`repro purged`) |
| R22-4 | fixed | 97a7237 | `fix07::a_ready_cannot_list_a_channel_or_a_conversation_twice`; the ready line of `damaged.rs` |
| R10-8 | fixed as asked (removals honoured, and marked); the rest left open | 97a7237 | `fix07::a_removal_says_whether_it_was_signed` (verify-03's test, turned to the chosen behaviour) |
| R10-9 | fixed live; on reload left open | 97a7237 | `fix07::an_older_edit_does_not_replace_a_newer_one` (verify-03's test, un-ignored) |
| damaged.rs applies frames to `State` | done | 97a7237 | `every_kind_of_frame_is_read`, `damaged_frames_are_refused_or_read_never_more` |
| R10-2 | fixed | 8642630 | `damaged.rs` `fix07_candidates_have_an_end`, `fix07_offers_have_a_rate`, `fix07_a_stun_request_from_where_the_server_is_not_is_dropped` |
| R10-4 | fixed | 8642630 | `fix07_m_lines_of_nobody_have_an_end` |
| R10-5 | fixed | 8642630 | `hostile.rs` `fix07::leaving_a_call_that_is_stuck_ends` |
| R10-6 | fixed | 8642630 | `fix07::an_offer_lost_to_a_full_queue_ends_the_call` |
| R10-7 | fixed | 99fd8fe | `fix07::an_ephemeral_message_passed_on_again_is_not_shown_again`, the unit test in `ephemeral.rs` |

### R10-1, R22-1: State is bounded in bytes

- `core/src/wire.rs` has size bounds for everything a client keeps:
  `MAX_ID` 256 bytes (ids, keys, hashes, signatures), `MAX_NAME` 256,
  `MAX_TOPIC` 1024, `MAX_CONTENT` and `MAX_META` 64 kB, `MAX_MSG_FILES` 64
  of `MAX_FILE_NAME` 1024, `MAX_LIST` 256 (a member's groups, a channel's
  `can`, a server's features), `MAX_VIEWERS` 1024, `MAX_GROUPS` 1024,
  `MAX_PACKAGES` 64 kB (the `desktop`/`native` JSON of the server info).
  They are 4 to 16 times what the server sends, so a later server fits.
- `Frame::parse` refuses a frame that carries more (`Frame::fits`):
  `message`, `history`, `messages`, `edited`, `file_changed`, `member`,
  `members`, `channel`, `dm`, `voice_state`, `server`, `challenge`,
  `ready`. The session reports it as `Event::Unreadable("larger than any
  server sends")`, as it does any frame it cannot read. A frame is refused
  whole, not cut, so `verified` keeps its meaning.
- `State` checks the same again for whatever it is handed (`State::apply`
  is public), and holds byte budgets: a log `MAX_LOG_BYTES` 32 MB, all
  logs `MAX_LOGS_BYTES` 256 MB, members `MAX_MEMBERS_BYTES` 128 MB, voice
  `MAX_VOICE_BYTES` 64 MB, weighed by `state::weigh` and its twins. Past a
  log's budget the oldest messages go (the newest when the log is being
  read backwards), and `more_before`/`more_after` say so, as with
  `MAX_LOG`. Past the budget of all logs, the oldest messages of the
  largest other log go. A member or voice state past its budget is not
  taken in, as one past `MAX_MEMBERS` is not.
- Measured with the review's `repro log-bytes`: 400 messages of 4 MB are
  now refused at `Frame::parse`; 400 of the largest that fit (128 kB)
  leave 32 MB in the log instead of 51 MB, and 12 logs of them 256 MB
  instead of about 420 MB.

### R10-3, R19-3, R22-2: reactions a message brings

`Message::mend` (called by `Frame::parse` for `message`, `history` and
`messages`, and by `State` on every insert) drops reactions that are empty,
longer than `MAX_EMOJI`, counted `n: 0` or given twice (the first is kept),
and keeps at most `MAX_REACTIONS`. `MAX_REACTIONS`/`MAX_EMOJI` moved to
`wire.rs` and are re-exported from `state`, so `state::MAX_REACTIONS` still
works. **`me` stays the server's word**: nothing signed says whether this
user reacted, and a reaction frame that does is counted live as before.

### R22-3, R22-4

`purged` and `ready` look conversations and channels up in a `HashSet`, so
each costs O(logs + DMs): 20 purges and 5 readies against 12 000 logs take
well under a second in a debug build (they took 0.16 s and 0.21 s *each*
in release before). A `ready` keeps the first of each channel id and
conversation id.

### R10-8: deletions and purges nobody signed (conservative fix)

Still applied: a server can withhold a message anyway, and verify-03
found nothing false is shown. New: each `Log` keeps `removed`, its last
`MAX_REMOVED` (64) removals, each `Removed { id, seq, author, by, signed }`.
A `deleted` is `signed` when `Deleted.verified` held; a `purged` never is,
and names no `by`. A UI can mark "removed by the server" next to "deleted
by its author". The native client does not show it yet.

Left open (proposed Known-gaps wording, after gap 24 or wherever the docs
session puts the core's gaps):

> The core applies every `deleted` and `purged` a server sends, signed or
> not: a server can withhold a message anyway. It remembers in
> `Log::removed` whether each removal was signed, but neither client shows
> the difference yet, so a message the server took away looks like one its
> author deleted. A `purged` carries no signature at all.

### R10-9: older edits

`State` ignores an edit whose signed `ts` is not later than the edit a
*verified* message holds. Only a verified message's edit is held to, so a
forged edit with a time far ahead cannot keep the author's own edits out.
(The existing unit test `an_edit_is_checked_against_the_author_of_the_message`
gave the forged edit the same ts as the real one; it now uses a later ts
so that it still tests what it means to.)

Left open, as verify-03 found: on a reload the server can send any earlier
signed version in `history`. Proposed Known-gaps wording:

> A signature proves that the author wrote a version of a message, not
> that it is the latest. Within a session the core keeps the newest edit
> it has seen; after a reload a server can show any earlier version, the
> original text included, as verified. Closing this needs signed edit
> chains or the author's client remembering its own latest edit.

### R10-2: ICE candidates and offers

In `Voice` (`core/src/voice.rs`):

- a description may carry at most `MAX_SDP_CANDIDATES` (16) candidates, and
  a connection take `MAX_REMOTE_CANDIDATES` (64) different remote addresses
  over all descriptions; past either the call ends ("too many candidates");
- offers are a token bucket: `OFFER_BURST` (64) at once, one more every
  `OFFER_EVERY` (250 ms); past it the call ends ("too many offers"). An
  honest server has one offer out at a time (`server/src/voice.rs`,
  `negotiate`), so it never comes near. `Voice::offer_at(now, …)` is new
  (`Voice::offer` calls it with `Instant::now()`), so `Voice` stays
  without a clock of its own;
- a STUN binding request from an address the server never named as a
  candidate is dropped before the engine sees it: the server is ICE-lite
  and asks nothing, and such a request would add a peer-reflexive
  candidate for good.

An offer now costs about 0.1 µs a byte (measured: 12 ms for 120 m-lines),
so at most ~50 ms at the 512 kB bound, and offers at the bucket's rate
cost at most about a tenth of a core. The Call task stays responsive:
each step is bounded, and datagrams, timers and commands are taken between
offers as before.

### R10-4: MAX_TRACKS

`MAX_TRACKS` (512) now bounds the m-lines a connection takes: the `m=`
lines of each description and the different `a=mid`s over all of them,
whether or not a line is live or of anyone ("too many tracks"). The live
tracks check stays. str0m keeps a receive buffer of up to 4096 packets per
(m-line, payload type, rid); only Opus, VP8 and H.264 are taken, so that is
a few per line. Worst case, in theory: 512 lines × 3 × 4096 × 2000 bytes.
Audio buffers time out after a second; video waits for a complete frame.
Not changed further: the server's own cap is 128 lines.

### R10-5: Call::leave

`leave` drops the event queue first, so a task waiting to hand on an
event goes on; puts `Leave` in with `try_send`, never waiting for room, and
drops its sender so a full queue ends the task once drained. Should the
task still not end within `LEAVE_WITHIN` (3 s), it is aborted and the
server told from here (`voice_leave`, again within 3 s). `leave` never
waits longer than 6 s.

### R10-6: a lost offer

`Call::signal` sets a flag shared with the task when the command queue is
full; the task checks it each turn and ends the call as "overrun". (Before,
it tried to queue a `Closed("overrun")` into the same full queue.)

### R10-7: ephemeral messages shown again

- `ephemeral::until(e, now_ms)`: the end of a message's time, `ts + ttl`
  by its author's signed clock, never more than `ttl` from now.
- `ephemeral::Seen`: remembers (author, id) of every message taken until
  `ts + ttl + SLACK_MS`, when `fresh` would refuse it anyway; at most 4096,
  the soonest to end forgotten first; ids over 128 bytes are not taken.
- The native client (`native/src/ui.rs`, the `Frame::Eph` arm) counts
  down from `until` and does not show a message that `Seen` has taken
  before, whether it ran out or was put away meanwhile. A message whose
  time is already up is not shown at all. This is the only change under
  `native/`; it has no test of its own there (the core's tests cover
  `until` and `Seen`; native's own message handling has no test harness
  for frames).

## Protocol and API changes

No protocol change: nothing on the wire changed, and no server sees a
difference. An honest server's frames are within every new bound with a
margin of 4 or more (checked against `server/src/proto.rs`).

Public API of `schatter-core`, all additions:

- `wire`: `MAX_ID`, `MAX_NAME`, `MAX_TOPIC`, `MAX_CONTENT`, `MAX_META`,
  `MAX_MSG_FILES`, `MAX_FILE_NAME`, `MAX_LIST`, `MAX_VIEWERS`, `MAX_GROUPS`,
  `MAX_PACKAGES`, `MAX_REACTIONS`, `MAX_EMOJI`; `Frame::fits`;
  `Message::fits`, `Message::mend`; `fits` on `Member`, `Channel`, `Dm`,
  `Group`, `VoiceState`, `ServerInfo`, `Ready`.
- `state`: `MAX_LOG_BYTES`, `MAX_LOGS_BYTES`, `MAX_MEMBERS_BYTES`,
  `MAX_VOICE_BYTES`, `MAX_REMOVED`, `weigh`, `Removed`, `Log::removed`
  (`Log` has a private field now; nothing outside the crate builds one).
- `voice`: `Voice::offer_at`.
- `ephemeral`: `until`, `Seen`.

Behaviour others can see: `Frame::parse` refuses frames over the bounds;
`Call::leave` may now return after telling the server itself.

## Checks

Run on this branch at its last commit (the native block ran during the
last, state-only commit; nothing native uses changed in it).

| Check | Result |
|---|---|
| `cargo fmt --all` | clean |
| `cargo clippy --workspace --all-targets` | no warnings |
| `cargo test --workspace` | all pass (core: 24 unit, 9 `damaged`, 28 `hostile`, 10 `session`, 2 `voice`) |
| `pnpm --dir client check` / `test`, `e2e/smoke.mjs`, `e2e/older.mjs` | not run: nothing under `client/` or `server/` changed, and neither uses the core |
| native `cargo fmt --all --check` | clean |
| native `cargo clippy --workspace --all-targets` | no warnings |
| native `cargo test --workspace --no-fail-fast` | all pass but `ui::i18n::tests::every_key_the_window_asks_for_is_there` (`people.details`), which fails on `main` too (fix-09's) |
| native `./e2e.sh` | `tests/e2e` passes; `tests/look.rs` `the_window_with_something_in_it` fails with "the program never said: a game from the button", as on `main` (fix-09's) |
| native `./interop.sh` | stops at "waiting for getByTestId('member-<id>')", as on `main` (fix-09's); the checks after it did not run |

## Doc changes needed

1. `docs/ARCHITECTURE.md` → "The Rust core", rule 2 ("Everything has an
   end", ~line 777). New wording:

   > 2. **Everything has an end.** A frame is at most 16 MB, a session
   >    description 512 kB with at most 16 candidates, a connection 512
   >    m-lines, 64 remote addresses and 64 offers at once (one more every
   >    250 ms); the queues between the core and its user are bounded, and
   >    media that finds one full is dropped. Every text and list a client
   >    keeps has a longest length (`wire::MAX_*`, four times or more what a
   >    server sends), and a frame that carries more is not read. What a
   >    server says in an error is quoted in a few hundred bytes.

2. Same section, rule 3 ("Nothing waits for ever"), add at the end:

   > Leaving a call takes at most six seconds, whatever the call's task is
   > waiting for.

3. Same section, the **State** item (~line 792). New wording:

   > - **State.** What a client knows about a server, built from `ready` and
   >   kept up by applying frames: members, channels, who is in voice, and a
   >   log of at most 2000 messages per channel, each with at most 64 kinds of
   >   reaction, whether they came one by one or with the message (`me` on
   >   those is the server's word). A log holds at most 32 MB and all logs
   >   256 MB, members 128 MB and voice 64 MB; past that the oldest messages
   >   go, and a member or voice state past it is not taken in. A channel or
   >   conversation listed twice is taken once. The log is a window that
   >   moves: a page from further back lets the newest go, and the log says
   >   that newer messages are missing (a message that arrives meanwhile is
   >   not put in after the gap); a page forward lets the oldest go. An edit
   >   is checked here, against the author of the message it edits, and one
   >   older than the edit held is not taken. Every `deleted` and `purged`
   >   is applied, signed or not; the log remembers its last 64 removals
   >   and whether each was signed (`Log::removed`).

4. Same section (or the voice part of it, wherever the track count is
   named): add

   > A voice connection's receive buffers are str0m's: up to 4096 packets
   > per m-line and payload type, so the bound on lines is the bound on
   > what can be buffered. A STUN request from an address the server did
   > not name is dropped: the server is ICE-lite and asks nothing.

5. "Ephemeral messages", the Rust core bullet (~line 271). Add after
   "(`ephemeral::fresh`)":

   > It says until when one is to be shown, `ttl` from when it was signed
   > and never longer than `ttl` from now (`ephemeral::until`), and
   > remembers which it passed on for as long as a server could hand them
   > out again (`ephemeral::Seen`).

   and change the native client sentence to:

   > The native client holds them in memory like the web client (…),
   > counts the time down from when the author signed it, shows each once
   > even if a server passes it on again, writes a file only …

6. "Messages" (~line 183): after "A server can still withhold any of these
   or show an older signed state; it cannot invent one." add:

   > Within one session the core keeps the newest edit it has seen of a
   > message; after a reload, an older one can be shown (Known gaps).

7. Known gaps: add the two entries proposed above under R10-8 and R10-9.

8. `docs/testing.md`, if it counts the core's tests or describes
   `damaged.rs`: `damaged.rs` now applies every frame it reads, honest and
   damaged, to a `State` and checks every bound the state promises; it
   also checks a list of frames larger than any server sends, which must
   be refused.
