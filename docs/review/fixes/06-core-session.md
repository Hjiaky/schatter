# Fixes 06: the core's session, verification and signed strings

Branch `claude/fix-06-core-session`. Findings from
`docs/review/09-core-session.md`, `10-core-state.md` (R10-10 to R10-12),
`11-signing.md` (R11-3, R11-6), `21-fuzz-server.md` (R21-3),
`22-fuzz-core.md` (R22-5, R22-6) and `verify-03-core-verify.md`.

Every new test is in a block marked `fix-06`. Each was checked to fail with
its fix reverted (one mutation at a time, see "Mutation check" below).

## Per finding

| ID | Status | Where | Test |
|----|--------|-------|------|
| R09-1 | fixed | `core/src/verify.rs` (`audit`), `native/src/ui/dialogs.rs` | `hostile.rs`: `an_audit_entry_without_a_signature_is_not_taken_as_the_actors` (V3's, un-ignored, extended); `damaged.rs`: two audit lines, `checking_damaged_frames_ends_in_yes_or_no`; native: `an_entry_nobody_signed_is_shown_as_the_servers_word` |
| R09-2, R10-12 | fixed | `core/src/session.rs` (`Queued`, `MAX_QUEUED`, `Session::waiting`) | `hostile.rs`: `what_waits_to_be_taken_has_an_end_in_bytes` |
| R09-3 | fixed | `core/src/session.rs` (`check`, `Frame::Error`) | `hostile.rs`: `after_the_login_an_error_is_short_and_a_server_is_itself`; `damaged.rs`: an `error` line with a `ref` that is no id |
| R09-4 | fixed | `core/src/session.rs` (`check`, `Frame::Server`) | `hostile.rs`: `after_the_login_an_error_is_short_and_a_server_is_itself` |
| R09-5 | fixed | `core/src/session.rs` (`connect`, and a task that reports a panicked session as `Closed`) | `hostile.rs`: `a_ping_period_of_zero_is_refused` |
| R09-6, R11-6 | fixed | `core/src/session.rs` (nonce is exactly 64 lowercase hex digits, checked before it goes into the proof) | `hostile.rs`: `a_challenge_needs_a_nonce_of_its_own` |
| R09-7 | fixed | `core/src/session.rs` (`send` takes `t.handshake`) | none that can fail today, as the review says: both frames fit the kernel's send buffer |
| R09-8 | fixed | `core/src/tls.rs` (`with_protocol_versions(&[TLS13])`) | `session.rs`: `tls_older_than_1_3_is_refused` |
| R09-9 | fixed | `core/src/session.rs` (`run`: the read arm pauses, nothing blocks) | `hostile.rs`: `a_consumer_that_takes_nothing_for_a_while_still_speaks` |
| R09-10 | fixed | `core/src/session.rs` (`Seen`, `Frame::Reactions`) | `hostile.rs`: `who_reacted_is_who_signed` |
| R09-11 | fixed | `core/tests/hostile.rs` | `another_key_at_a_pinned_address_is_told_nothing`, `messages_asked_for_by_id_are_checked_too`, the R09-1/3/4 tests above |
| R10-10 | fixed, best effort | `core/src/identity.rs` (`wipe`) | `identity.rs`: `a_copy_of_the_secret_is_wiped` (tests the wipe; that each copy is wiped cannot be observed from a test) |
| R10-11 | fixed | `core/src/http.rs` | `http.rs`: `a_body_is_framed_one_way_only`, `an_interim_answer_is_not_the_answer` |
| R11-3 | fixed | `core/src/verify.rs` (every helper) | `hostile.rs`: `a_message_cut_along_other_lines_is_not_verified` (V3's, un-ignored, extended), `nothing_signed_is_read_along_other_lines`; `damaged.rs`: a `message` line whose id, channel and meta end a line, `checking_damaged_frames_ends_in_yes_or_no` |
| R21-3 | left open (tried, reverted) | see "Left open" | none |
| R22-5 | fixed | `core/src/address.rs` (`MAX_HOST` 253) | `address.rs`: `a_host_is_as_long_as_a_host_may_be_with_a_scheme_or_without` |
| R22-6 | fixed per frame; per second left open | `core/src/session.rs` (`MAX_CHECKED` 1000) | `hostile.rs`: `a_page_asks_for_so_many_checks_and_no_more` |

The verifier's R10-8 and R10-9 tests (`State`) belong to fix-07 and were
not brought over.

### What each fix does

- **R09-1.** `verify::audit` now gives:
  - `Some(true)`: the actor signed it. Either the entry carries a `sig` over
    `schatter-act-v1`, or it is a `message_delete` with no `sig` of its own
    whose `act` holds the moderator's deletion signature, which is checked
    with `verify::deleted` against the entry's `actor`. The `ts` inside must
    equal the entry's `ts`.
  - `Some(false)`: a signature that does not match, or a `message_delete`
    whose fields inside are missing, of the wrong type, of the wrong form
    (an id that is no id) or signed by someone else.
  - `None`: nothing is signed (an action logged by a server of an older
    version). The verifier showed that an honest server still serves these,
    so they are not painted as forged. The doc comment of
    `AuditEntry::verified` and `verify::audit` say this is the server's
    word. Native now shows it in the danger colour as "not signed: only the
    server says so" (`native.audit.serverWord`), not in the grey of
    "signed".
  - The public type is unchanged (`Option<bool>`); only its meaning for
    `message_delete` entries changed, from `None` to `Some(_)`.
- **R11-3.** Every `verify::*` helper first holds what goes into the signed
  string to the form the server holds senders to: `proto::valid_id` for
  message, poke, action and ephemeral ids; a channel that is non-empty, at
  most 64 bytes and one line; `meta` and `to` one line; `ts` within
  `0..=MAX_TIME_MS`; the server id one line. Whatever fails is not verified
  (`false`, or `Forged` for reactions, pokes and ephemeral messages, as
  before for a bad signature).
- **R21-3.** Tried and reverted, see "Left open". The core itself now
  checks every field before it builds a signed string (above; the challenge
  nonce before the proof is checked), and `damaged.rs` runs every verify
  helper on 100 000 damaged frames.
- **R09-2 / R10-12.** The session counts the wire bytes of every frame it
  queues as an event and subtracts them when `Session::next` takes it. While
  16 MB (`MAX_QUEUED`) or 256 events wait, nothing more is read. At most
  16 MB plus one frame of 16 MB waits. `Session::waiting()` (new, public)
  says how many bytes wait. Per-list caps in `wire.rs` (the 9× from wire to
  heap) belong to fix-07.
- **R09-9.** An event is queued with `try_send` only when there is room, so
  the session task never blocks on a slow consumer. While reading is paused,
  requests and pings still go out, and the idle clock is not counted: it
  starts again when reading does. A program that awaits `Handle::request`
  from the task that takes events no longer deadlocks against a full queue.
- **R09-3.** After the login, `error` is put through `brief` (`code` 64
  bytes, `message` 300 bytes) and `ref` is dropped unless it is at most 64 bytes of
  ASCII letters, digits, `_` and `-` (an id, or a word such as `voice_join`
  or `screen_start`, which the server uses and native relies on; a first
  version that kept only valid ids broke native's voice e2e test).
- **R09-4.** After the login, a `server` frame that names another id is
  `Event::Forged { what: "server", … }`.
- **R09-5.** `Timeouts { ping: 0 }` is refused with
  `Error::Invalid("a ping period of zero")`. In addition, a task waits on
  the session task and sends `Closed::Remote("the session failed")` if it
  ever panics, so the consumer always gets `Closed`.
- **R09-6 / R11-6.** The challenge nonce must be exactly 64 lowercase hex
  digits, as the server makes it. The id is checked first (`ServerProof`),
  then the nonce (`Protocol`), then the signature (`ServerProof`).
- **R09-7.** `hello` and `auth` are written under `t.handshake`.
- **R09-8.** TLS 1.3 only. The `tls12` feature of rustls stays in
  `core/Cargo.toml` (so the lock files do not change); the config no longer
  offers 1.2.
- **R09-10.** The session remembers the channel of up to 4096 messages that
  passed through it verified (oldest forgotten first). A `reactions` frame
  for one of them is passed on with only the items whose signature checks
  for that channel. A `reactions` frame for a message not seen in this
  session is `Event::Unreadable` and dropped: it cannot be checked. No
  program in the repository sends `reactions_get` today.
- **R22-6.** At most 1000 signatures are checked per frame (history,
  messages, audit, reactions). Messages beyond that are passed on with
  `verified: false`, audit entries with `None`, reaction items left out.
  Honest pages hold at most 100. Not done: a bound per second. The work is
  still linear in the bytes a server sends (a server can send many frames
  of 1000 messages), and a throttle would also slow an honest burst.
- **R10-10.** The seed, the byte copy in `secret_hex`, and the secret text
  in `export`/`import` are overwritten when done (`fill(0)` and
  `std::hint::black_box`, no new dependency). Best effort: the strings
  `secret_hex` and `export` return are the caller's, and a `String` that
  grew may have left copies the allocator holds.
- **R10-11.** A second `Transfer-Encoding` line, or `Transfer-Encoding` with
  `Content-Length`, is refused. Up to 4 interim (1xx) heads are skipped
  before the answer; more, or an interim head alone, is an error.
- **R22-5.** The host is at most 253 characters, with a scheme or without.

### Left open

- **R21-3.** The `debug_assert!`s were added to every `*_payload` in
  `proto` and broke three tests in `server/tests/protocol.rs`
  (`a_crowd_of_broken_clients_breaks_nothing`,
  `requests_no_browser_would_send`, `the_voice_port_answers_no_stranger`):
  the server builds `message_payload`, `message_payload_v2`, `react_payload`
  and `act_payload` from what a client sent *before* it checks those
  fields (it checks the signature first, then that the channel or message
  exists). The review's premise ("every field it signs is validated first")
  does not hold. Nothing is forged by it (a later lookup refuses the
  channel), but with the assertions a hostile client could panic a debug
  server, so they were taken out again. Proposed: the server session first
  checks `channel`, `id` and `meta` to be one line before it verifies, then
  the assertions can go in. Proposed Known-gaps wording: "The signed
  strings of `proto` do not refuse a field that ends a line; every caller
  must check its fields first, and the server checks some only after the
  signature."
- **R22-6, per second.** Proposed Known-gaps wording: "A server can make a
  client check up to 1000 signatures per frame it sends; how many it can
  ask for in a second is bounded only by how fast it sends."
- **R10-10, the returned copies.** Proposed wording (or a line in "The Rust
  core"): "The core wipes the copies of the secret it makes; what
  `Identity::secret_hex` and `Identity::export` return is the caller's to
  wipe."

### Mutation check

Each fix was reverted alone and its test(s) run: R09-1, R11-3 (message,
edit meta, reaction, deletion), R09-2, R09-3,
R09-4, R09-5, R09-6, R09-8, R09-9, R09-10, R22-5, R22-6, R10-10 and R10-11
(each of the three checks) all failed with the fix reverted and
pass with it. R09-7 has no test, as the review expected. The R10-11 test of
a second `Transfer-Encoding` first passed without its fix (the body was
over the test's limit anyway) and was changed until it did not.

## Protocol changes others can see

None on the wire. The core is stricter with what it takes, and every
server of this repository already sends what it now requires:

- The challenge nonce: exactly 64 lowercase hex digits (the server makes 32
  random bytes).
- TLS 1.3 only. A reverse proxy in front of a server that speaks only TLS
  1.2 is no longer reached by the core. The server itself speaks only 1.3.
- Messages, edits, reactions, deletions, pokes and ephemeral messages whose
  ids, channels or times are not of the form a server takes from senders
  come out unverified. A server that stored such messages before it checked
  them would see them shown as unsigned.
- `reactions` is passed on only for a message seen in the same session.
- Public API of `schatter-core`: new `Session::waiting()`; `Timeouts::ping`
  of zero is refused by `Session::connect`; `verify::audit` gives `Some(_)`
  for `message_delete` entries without a `sig`.

## Doc changes needed

- `docs/ARCHITECTURE.md` → "The Rust core", 2 (what is bounded): replace
  "the queues between the core and its user are bounded" with "the queues
  between the core and its user are bounded in events (256) and in bytes:
  while 16 MB of frames wait to be taken, nothing more is read; requests
  and pings still go out, and the server's silence is not counted while
  reading waits."
- Same section, on errors: "What a server says in an error is quoted in a
  few hundred bytes" now holds after the login too; add "and what it refers
  to only if that is an id or a word of at most 64 characters".
- Same section, on signatures: add "Before a signature is checked, what is
  in the signed string is held to the form the server holds a sender to:
  ids are ids, channels and meta are one line, times are within
  `0..=MAX_TIME_MS`. A message cut along other lines is not its author's.
  At most 1000 signatures are checked per frame; what a frame lists beyond
  that is passed on unverified."
- Same section, on the handshake: "The challenge nonce is 64 lowercase hex
  digits, as the server makes it" and "Connecting, each step of the
  handshake and every write have a time" (now true of `hello` and `auth`).
- Same section, on `reactions`: replace "whoever keeps the messages checks
  those" with "the session checks each against the channel of the message,
  which it remembers for the last 4096 messages it passed on; of a message
  it has not seen, the list is dropped."
- Same section, on `server` after the login: "A `server` frame that names
  another id is reported as forged, as a `ready` is."
- `docs/ARCHITECTURE.md` → TLS (and the comment in `core/src/tls.rs`, done):
  "The core speaks TLS 1.3 only, as every Schatter server does."
- `docs/ARCHITECTURE.md` → Actions / audit log: "An audit entry is the
  actor's when its signature checks: the action's own, or for a moderator's
  deletion the deletion signature inside it. An entry with no signature
  (logged by an older server) is shown as the server's word, in a warning
  colour, never like a signed one."
- `native/README.md` / `docs/testing.md`: the new tests are in the `fix-06`
  blocks of `core/tests/hostile.rs`, `core/tests/damaged.rs`,
  `core/tests/session.rs`, and in the unit tests of `address.rs`,
  `http.rs`, `identity.rs` and `native/src/ui/dialogs.rs`.
- Known gaps: the two entries under "Left open" above.
- The web client still shows "not signed" audit entries in the same style
  as signed ones (`client/src/components/Moderation.svelte`). Not in this
  session's scope; whoever owns the web client should show them as the
  server's word too.

## Check results

- `cargo fmt --all`: clean. `cargo clippy --workspace --all-targets`: no
  warnings.
- `cargo test --workspace`: all pass (`server/tests/protocol.rs` 109,
  `core` hostile 28, damaged 6, session 11, lib 27, proto 4).
- `native`: `cargo fmt --all --check` clean; `cargo clippy --workspace
  --all-targets` no warnings; `cargo test --workspace` passes except
  `ui::i18n::tests::every_key_the_window_asks_for_is_there`
  (`people.details`, known, fix-09).
- `native/e2e.sh`: `e2e.rs` passes (twice); `look.rs` fails with "a game
  from the button" (known, fix-09). The base commit fails the same way.
  A first version of the R09-3 fix that dropped every `ref` but ids broke
  `e2e.rs` three times in three (native reads `ref: "voice_join"`); fixed,
  and the run compared with the base commit three times.
- `native/interop.sh`: fails waiting for `member-<id>` (known, fix-09).
- `pnpm --dir client …` and `node e2e/*.mjs`: not run; no client or server
  code changed.
