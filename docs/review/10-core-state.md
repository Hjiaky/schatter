# Review 10: core state, voice, identity and HTTP — gap report

Reviewed at `main` (2026-12-01). This is a review: nothing in the code was
changed. Scratch tests were run locally to confirm findings R10-1, R10-2 and
R10-3, then deleted. They are not committed.

## 1. Scope

Files read in full: `core/src/state.rs`, `core/src/voice.rs`,
`core/src/ephemeral.rs`, `core/src/http.rs`, `core/src/identity.rs`, plus the
parts of `core/src/session.rs`, `core/src/wire.rs`, `core/src/verify.rs`,
`core/src/tls.rs` and `core/src/address.rs` they depend on. Tests read:
`core/tests/{voice,session,hostile,damaged}.rs`. To check bounds the core relies
on, I also read the parts of the voice engine it uses (`str0m` 0.25.0 and its ICE
agent `is` 0.12.0) and the parts of `native/src` that use core identity and
ephemeral messages.

The rules applied are the ones in CLAUDE.md ("The core trusts no server") and
`docs/ARCHITECTURE.md` → "The Rust core":

> nothing a server, a network or a file sends may panic, hang or grow without
> end; what goes wrong is an `Error` or a closed session.

> **Everything has an end.** A frame is at most 16 MB, a session description
> 512 kB, a connection 512 tracks; the queues between the core and its user
> are bounded, and media that finds one full is dropped.

`docs/design/identity.md` covers the visual identity (design language and
themes), not the cryptographic identity, so it has nothing to say about
`core/src/identity.rs`.

## 2. Findings

| ID | Sev. | Where | In short |
|---|---|---|---|
| R10-1 | high | `core/src/state.rs:20-33`, `:268-281`, `:195-209` | `State` caps how many items it keeps but not how large each one is: a server can make the client hold tens of GB |
| R10-2 | high | `core/src/voice.rs:252-289` (str0m `is` agent `agent.rs:729-808`) | Every `voice_offer` adds its ICE candidates to the engine for good; offers are unlimited, so memory and CPU per offer grow without end |
| R10-3 | low | `core/src/state.rs:268-343`, `:455-481` | Reactions that come inside a `message`/`history` are kept as sent (count, length, `n`, `me`); "at most 64 kinds" only holds for `reaction` frames |
| R10-4 | low | `core/src/voice.rs:42`, `:370-389` | `MAX_TRACKS` counts live tracks, not the engine's m-lines or receive buffers; the documented "512 tracks" is not the bound it appears to be |
| R10-5 | low | `core/src/voice.rs:748-756`, `:786` | `Call::leave` can wait forever: it awaits `cmds.send` with no time limit while the task may be blocked in `events.send` |
| R10-6 | low | `core/src/voice.rs:668-680` | When the command queue is full, `Call::signal` loses a server offer and the "overrun" close too: the call goes on out of step |
| R10-7 | low | `core/src/ephemeral.rs:45-50` | A signed ephemeral message can be handed out again until `ts+ttl+10 min`. The core offers no signed end time, and the native client counts `ttl` from when the message arrives, so an expired or dismissed message comes back |
| R10-8 | info | `core/src/state.rs:361-380` | `deleted` and `purged` remove messages from the log whether or not anyone signed them; `Deleted.verified` is computed and then ignored by `State` |
| R10-9 | info | `core/src/state.rs:344-360` | Edits are not ordered: a server can reapply an older signed edit, and it shows as verified |
| R10-10 | info | `core/src/identity.rs:52-99` | Copies of the secret (`secret_hex`, `export`, the seed in `from_secret_hex`, `Clone`) are not zeroised; only `SigningKey` is |
| R10-11 | info | `core/src/http.rs:214-219`, `:234` | A second `Transfer-Encoding` line overrides the first; an interim `1xx` answer is returned as the answer |
| R10-12 | info | `core/src/session.rs:121-123`, `:241-242` | The event queue is bounded by count (256), not bytes: up to 256 × 16 MB frames can wait for a slow user |

### R10-1 — `State` keeps a bounded number of items of unbounded size

- **Severity:** high
- **Where:** `core/src/state.rs:18-33` (the bounds), `:104-131` (`ready`),
  `:195-209` (`member`), `:210-215` and `:422-428` (`former`), `:251-260`
  (`voice_state`), `:268-281` (`message`), `:282-343` (`history`), `:381-390`
  (`file_changed`). The fields have no length check anywhere on the way in:
  `core/src/wire.rs:849-874` (`Message`), `:522-544` (`Member`), `:921-941`
  (`VoiceState.viewers`), `:821-825` (`FileRef`). `Frame::parse`
  (`wire.rs:1278`) is plain `serde_json`, and `session::check`
  (`session.rs:898-1008`) checks signatures and cards but no sizes.
- **Rule broken:** "nothing a server, a network or a file sends may panic,
  hang or grow without end". Also the module's own promise,
  `state.rs:5-6`: "It holds no more than the server could make it hold in one
  frame, plus a bounded log per channel".
- **Failure scenario:** a hostile server (or a changed one) creates 1 channel
  and sends 2000 `message` frames. Each has a 1 MB `content`, which needs no
  valid signature: `verified` is just false. `State` keeps all 2000, so 2 GB
  for one channel. Up to 2000 channels and 10 000 conversations can each hold
  2000 messages, and a frame may be 16 MB, so the ceiling is in the terabytes.
  The same works through `member` (200 000 members, each name and `groups`
  list up to one frame), `members` (10 000 former names), `voice_state`
  (200 000 entries, each `viewers` list up to one frame) and `file_changed`
  (any number of `files` on a kept message). An honest server caps content at
  4000 characters and meta at 4 kB (`server/src/proto.rs:15-18`), so an
  honest log is about 2000 × 20 kB = 40 MB. The native client builds a
  `State` per server (`native/src/ui.rs`), so a server someone joined can
  exhaust the native process's memory, which ends more than "a call or a
  connection".
- **Confirmed:** a scratch test applied 300 `message` frames of 1 MB content
  each to a `State`. All 300 were kept: 314 572 800 bytes of content in one
  log.
- **Known gaps?** no
- **Suggested fix:** check lengths where `State` takes things in, using the
  server's own limits from `schatter_proto` (or copies of them) with some
  margin:
  - `content` ≤ 4000 characters, `meta` ≤ 4 kB, `files` ≤ the server's per
    message limit
  - names ≤ 32 characters, ids ≤ 64 bytes, `groups`/`viewers` ≤ a few hundred
    entries each

  A message that does not fit should be dropped (and reported as unreadable,
  like other impossible frames), not cut, so that `verified` keeps its
  meaning. As a backstop, keep a byte budget per `Log` (for example 64 MB) and
  trim the oldest messages when it is exceeded, as `trim` already does by count.
- **Suggested test:** `hostile.rs`: a server sends `message`, `history`,
  `member`, `voice_state` and `file_changed` frames with fields of 1 MB.
  Assert that the `State` they are applied to stays under a stated number of
  bytes (sum of `content.len()` over all logs, of names over all members).

### R10-2 — ICE candidates from every offer are kept for the life of the call

- **Severity:** high. Measured: by the 36th offer, taking one offer blocks
  the call's task for 37 s.
- **Where:** `core/src/voice.rs:252-289` (`Voice::offer`), which takes any
  number of offers, each up to `MAX_SDP` (`voice.rs:39`). In the engine,
  `str0m-0.25.0/src/change/sdp.rs:720-722` calls `add_remote_candidate` for
  every candidate in every remote description. `is-0.12.0/src/agent.rs:729-808`
  pushes each new address onto `remote_candidates`, and only an ICE restart
  clears that list (`agent.rs:997`). Candidate *pairs* are capped at 100
  (`agent.rs:918-926`); candidates are not. Each new candidate is also
  compared with all earlier ones (`find_pair_for_equivalent_remote_candidate`
  and the peer-reflexive scan, `agent.rs:754-779`), so each offer costs more
  CPU than the last.
- **Rule broken:** "nothing a server … sends may … grow without end"; the doc
  line "a session description 512 kB" reads as if 512 kB were the bound,
  but it is the bound per offer, and offers do not end.
- **Failure scenario:** after joining, the server sends `voice_offer` again and
  again. Each offer keeps the same ICE credentials and m-lines and adds
  ~8000 fresh `a=candidate` lines (400 kB). Each offer is accepted and
  answered; the engine's candidate list grows by ~8000 entries each time,
  and the time to take an offer grows with it. Nothing in the core limits
  how often a server may offer. The server can also grow the same list with
  STUN binding requests from many source ports, because it knows the
  client's ICE password from the SDP (`agent.rs:1535-1550`, peer-reflexive
  candidates).
- **Confirmed:** see "Scratch measurements" below. `Voice::offer` runs
  synchronously inside the `Call` task (`voice.rs:816-817`), so while it
  runs, that tokio worker is busy as well: no datagrams, no `leave`, no
  timers. This is a hang in all but name, and it grows with every offer.
- **Known gaps?** no. Gap 13 is about the server's engine, not the client's.
- **Suggested fix:** in `Voice::offer`, count the `a=candidate` lines of an
  offer and end the call above a small number (an honest server sends one
  host candidate, or a few). Also bound how many offers are taken without
  an ICE restart, or the total number of candidates seen
  (for example 64), and end the call past it. Optionally call
  `set_max_candidate_pairs` explicitly so the bound does not depend on a
  library default.
- **Suggested test:** `damaged.rs` or `hostile.rs`: 200 offers of 400 kB of
  fresh candidates each, using the `honest()` helper of `damaged.rs`. The
  call must end (or refuse the candidates) within a bounded time, and the
  last offer must take no longer than the first.

### R10-3 — reactions inside a message are kept as the server sends them

- **Severity:** low
- **Where:** `core/src/state.rs:268-281` and `:314-316` keep
  `Message.reactions` (`wire.rs:862-863`) unchanged. `MAX_REACTIONS` and
  `MAX_EMOJI` are enforced only in `react()` (`state.rs:455-470`), which is
  used for `reaction` frames.
- **Rule broken:** `docs/ARCHITECTURE.md` → "The Rust core", State: "a log of
  at most 2000 messages per channel, each with at most 64 kinds of
  reaction". The `state.rs:29-31` comment also says "one that sends more has
  the rest left off".
- **Failure scenario:** a `message` frame with 200 reactions, one with a 1 MB
  emoji, `n: 4294967295` and `me: true`. All of it is kept and shown. `me`
  says "you reacted" although no signature of the user's exists; reactions
  that come in a `reaction` frame need a signature, and these do not.
  Confirmed with a scratch test: 200 reactions on one kept message.
- **Known gaps?** no
- **Suggested fix:** when a message is put in (`insert`), drop reactions past
  `MAX_REACTIONS`, those with an empty or too-long emoji, and duplicates.
  Leave `me` as the server's word (it cannot be proven), and say so in the
  doc.
- **Suggested test:** `state.rs` unit test or `hostile.rs`: a `history` page
  with a message carrying 200 reactions, one with a 1000-byte emoji. Assert
  that at most 64 are kept and every emoji is ≤ 64 bytes.

### R10-4 — "512 tracks" bounds live tracks, not what the engine holds

- **Severity:** low
- **Where:** `core/src/voice.rs:42`, `:354-389`. `tracks` holds only tracks
  that are not inactive and have a known source. Removing an entry on
  `Direction::Inactive` frees a slot under `MAX_TRACKS`, but str0m keeps the
  m-line. For each m-line and payload type (and rid), str0m keeps a
  depacketizing buffer of up to 4096 packets
  (`str0m-0.25.0/src/packet/buffer_rx.rs:17`, `src/media/mod.rs:136`). Tracks
  without a known source are not counted at all (`voice.rs:358-365`), but str0m
  still receives them.
- **Rule broken:** the documented bound "a connection 512 tracks". The real
  bound on m-lines is whatever fits in a 512 kB description. Worst-case
  buffering is m-lines × payload types × 4096 packets × up to 2000 bytes
  (the receive buffer, `voice.rs:769`), which is gigabytes, not a figure
  anyone has stated.
- **Failure scenario:** a server offers tracks of nobody (no stream id that
  `source_of` knows), or cycles tracks to inactive and adds new ones. Then it
  sends RTP on all of them without ever completing a frame (no marker bit), so
  str0m holds packets until the reordering timeout or the 4096-packet cap.
  Whether the timeout keeps this small in practice was not measured.
- **Known gaps?** no. Gap 13 is the server-side twin ("a track that the library
  never gives back").
- **Suggested fix:** count m-lines in `Voice::offer`
  (`rtc.media(...)` over the offer's mids, or `a=mid` lines) and end the call
  above `MAX_TRACKS`, whether or not they have a source. State the
  per-track receive buffer in the architecture document.
- **Suggested test:** `damaged.rs`: an offer with 600 audio m-lines of no known
  source must end the call; a sequence of offers that turn tracks inactive
  and add new ones must end it once the m-lines pass the bound.

### R10-5 — `Call::leave` can hang

- **Severity:** low
- **Where:** `core/src/voice.rs:748-756` awaits `cmds.send(Cmd::Leave)` and only
  then drops `events`. The task (`run`, `voice.rs:779-789`) awaits
  `events.send(event)` for every event that is not media.
- **Rule broken:** "Nothing waits for ever." (`docs/ARCHITECTURE.md`, The Rust
  core, rule 3)
- **Failure scenario:** media fills the event queue (512) while the user is
  busy. Then the server's next offer adds a track, and the task blocks on
  `events.send(Track…)`. While it is blocked, the user's microphone
  (`send_voice`, `try_send`) fills the 512-slot command queue. The user then
  calls `leave()`: `cmds.send(Leave).await` waits for a slot. That slot frees
  only when the task runs, and the task runs only when `events` is read or
  dropped, which `leave` does after the send. The 3 s timeout covers only the
  `task` join.
- **Known gaps?** no
- **Suggested fix:** in `leave`, drop `events` first, or use
  `try_send(Leave)` and fall back to `task.abort()` after the 3 s.
- **Suggested test:** `hostile.rs`: a server floods RTP-free signalling (one
  `voice_offer` adding tracks) while the test neither reads events nor stops
  sending voice frames. Then `leave()` must return within a few seconds.

### R10-6 — a lost offer is not noticed

- **Severity:** low
- **Where:** `core/src/voice.rs:675-679`. If `try_send(cmd)` fails because the
  queue is full, `try_send(Cmd::Closed("overrun"))` fails for the same
  reason, and nothing else happens.
- **Rule broken:** the code's own intent ("a call that misses an offer is
  over") and "what goes wrong is an `Error` or a closed session".
- **Failure scenario:** as in R10-5, the command queue is full of
  microphone frames, and a `voice_offer` arrives. It is dropped. The server
  waits for a `voice_sdp` that never comes, while the call looks alive to the
  user.
- **Known gaps?** no
- **Suggested fix:** keep a flag (an `AtomicBool` shared with the task) that
  `signal` sets on overrun, and have the task end the call when it sees it.
  Alternatively, give signalling its own small queue, separate from media.
- **Suggested test:** unit test with a full command queue: `signal` of a
  `voice_offer` must lead to `VoiceEvent::Closed`.

### R10-7 — an ephemeral message can be shown again after it ended

- **Severity:** low
- **Where:** `core/src/ephemeral.rs:45-50` accepts a message until
  `ts + ttl + SLACK_MS`. The core returns no "show until" derived from the
  signed `ts`. The native client sets `until = now + ttl` at receipt
  (`native/src/ui.rs:1489`) and skips an id only while it still holds it
  (`ui.rs:1459`).
- **Rule broken:** `docs/ARCHITECTURE.md`, Ephemeral messages: "a server cannot
  hand an old one out again later". The window is right, but within it a
  message that already expired or was dismissed comes back for a full `ttl`.
  So a 24 h message can be on screen for up to about 48 h 10 min, and a
  dismissed one reappears.
- **Failure scenario:** the server passes on a signed `eph` with `ttl` 86 400
  and passes it on again 23 h later. The client shows it again for another
  24 h.
- **Known gaps?** no. Gap 20 covers pokes only.
- **Suggested fix:** add `ephemeral::until(e) -> i64` (`ts + ttl·1000`, capped
  at `now + ttl`) to the core and use it for the countdown. Optionally keep
  the ids of messages that ended until their window closes.
- **Suggested test:** `ephemeral.rs` unit test for `until`. In `hostile.rs`,
  the same `eph` sent twice, 15 s apart, with `ttl` 10: the second may pass
  `fresh`, but `until` must already be in the past.

### R10-8 — deletions and purges are applied without a signature

- **Severity:** info
- **Where:** `core/src/state.rs:361-367` ignores `Frame::Deleted.verified`.
  `state.rs:368-380` applies `purged`, which carries no signature at all.
- **Rule broken:** none outright. A server can withhold messages anyway
  (`wire.rs:870`). But the core computes whether a deletion was signed and
  then removes the message either way, so a user of `State` cannot show
  "removed by the server" as distinct from "deleted by its author".
- **Known gaps?** no
- **Suggested fix:** either document that `State` applies every deletion, or
  keep the message with a mark when `verified` is false.
- **Suggested test:** `state.rs` unit test: a `deleted` with a bad signature,
  asserting whichever behaviour is chosen.

### R10-9 — older edits can be applied again

- **Severity:** info
- **Where:** `core/src/state.rs:344-360` takes any signed edit, whatever its
  `ts` compared with the one it replaces.
- **Failure scenario:** the author edits a message twice. The server sends the
  first edit again, and the message shows the first version, verified.
- **Known gaps?** no (but within "a server can withhold or reorder messages",
  `wire.rs:870`)
- **Suggested fix:** ignore an edit whose `ts` is not later than the edit
  already held, and say so in the doc.
- **Suggested test:** `state.rs` unit test: two signed edits, applied newest
  first. The newest stays.

### R10-10 — copies of the secret are not wiped

- **Severity:** info
- **Where:** `core/src/identity.rs:52-71` (`seed` and `secret` arrays on the
  stack), `:79-81` (`secret_hex` returns a `String`), `:90-99` (`export`),
  `:21` (`#[derive(Clone)]`). `SigningKey` itself is zeroised on drop
  (ed25519-dalek's default `zeroize` feature; `Cargo.lock` shows the
  dependency).
- **Rule broken:** none written down. The architecture document does not
  promise zeroisation.
- **Suggested fix:** return `Zeroizing<String>` from `secret_hex`/`export`,
  and wipe `seed` after use. Or state in the doc that the core does not
  zeroise copies.
- **Suggested test:** none practical. A doc line is enough.

### R10-11 — two HTTP header details

- **Severity:** info
- **Where:** `core/src/http.rs:214-219`: each `Transfer-Encoding` line replaces
  `chunked`, so `chunked` followed by a second line `identity` reads the body
  until close. That is still bounded by `max_body` and the deadline.
  `http.rs:234`: a `100 Continue` (or any 1xx) is returned as the final
  answer with an empty body. `ok()` is false, so callers fail safely.
- **Suggested fix:** refuse a second `Transfer-Encoding` or `Content-Length`
  alongside `Transfer-Encoding` (request smuggling hygiene). Skip 1xx heads
  and read the next one, at most a few times.
- **Suggested test:** two lines in `what_a_server_should_not_send_is_refused`.

### R10-12 — the session's event queue is bounded by count only

- **Severity:** info (outside this area's files; noted for the session review)
- **Where:** `core/src/session.rs:121-123`, `:241-242`, `:857`
- **Failure scenario:** a user that reads slowly lets up to 256 parsed frames
  of up to 16 MB each wait, about 4 GB.
- **Suggested fix:** a byte budget for queued frames, or a smaller
  `MAX_FRAME` for everything but `ready`/`history`.

### Scratch measurements

Scratch test (release build, `Voice` driven directly as in `damaged.rs`,
deleted after the run):

| Offer | Fresh candidates sent so far | Time to take that one offer |
|---|---|---|
| 1 | 8 210 | 0.61 s |
| 6 | 47 500 | 5.9 s |
| 11 | 86 937 | 11.4 s |
| 16 | 125 653 | 16.1 s |
| 21 | 164 331 | 21.3 s |
| 26 | 202 970 | 27.4 s |
| 31 | 241 474 | 32.2 s |
| 36 | 280 152 | 36.8 s |

Every offer was under 512 kB and was accepted. The time per offer grows
linearly with the candidates already held, so the total grows with the
square. The same run applied 300 `message` frames of 1 MB content and 200
reactions each to a `State`. It kept all 300 (314 572 800 bytes of content)
and all 200 reactions on a message (R10-1, R10-3).

## 3. Growth inventory

| Collection | Cap | Where | Bytes per entry bounded? |
|---|---|---|---|
| `State.channels` | 2000 (`MAX_CHANNELS`) | `state.rs:27`, `:108`, `:217-229` | no (one frame each; R10-1) |
| `State.members` | 200 000 (`MAX_MEMBERS`) | `state.rs:26`, `:111-116`, `:201` | no (R10-1) |
| `State.groups` | one `ready` frame | `state.rs:117` | no; replaced only by `ready` |
| `State.dms` | 10 000 (`MAX_DMS`) | `state.rs:28`, `:119`, `:243-248` | no (R10-1) |
| `State.voice` | 200 000 | `state.rs:120-126`, `:253` | no, `viewers` unbounded (R10-1) |
| `State.logs` (number) | channels + dms known (≤ 12 000) | `state.rs:269`, `:288`, `:129-131` | n/a |
| `Log.messages` | 2000 (`MAX_LOG`) | `state.rs:20`, `:442-453` | no (R10-1) |
| `Message.reactions` | 64 via `reaction`; unbounded via `message`/`history` | `state.rs:31`, `:465` | 64 bytes via `reaction` only (R10-3) |
| `Message.files` | none | `state.rs:386-388` | no (R10-1) |
| `State.former` | 10 000 | `state.rs:422-428` | no (R10-1) |
| History page per frame | 2000 kept, sorted first | `state.rs:305-313` | n/a |
| `ephemeral::files` list | 10 files, 8 MB total | `ephemeral.rs:24-27`, `:68-80` | yes (name ≤ 255, mime ≤ 100) |
| `Incoming` per message | signed sizes ≤ 8 MB | `ephemeral.rs:255-273` | yes; piece ≤ 192 kB |
| Ephemeral messages held | none in core (native: 200, 64 MB / 128 MB) | `native/src/ui.rs:1480` | content cut in native |
| `Voice.tracks` | 512 live (`MAX_TRACKS`) | `voice.rs:42`, `:370` | engine m-lines not counted (R10-4) |
| Engine remote ICE candidates | none | str0m `sdp.rs:720`, `is` `agent.rs:808`, `:1549` | R10-2 |
| Engine candidate pairs | 100 (library default) | `is` `agent.rs:918` | yes |
| Engine depacketizing buffer | 4096 packets per (m-line, pt, rid) | str0m `buffer_rx.rs:17` | ≤ 2000 bytes each (`voice.rs:769`) |
| `Voice.queued` | drained by every `poll` | `voice.rs:151`, `:322` | yes |
| `Call` events / commands | 512 each | `voice.rs:604`, `:655-656` | media dropped when full; see R10-5, R10-6 |
| Session events / requests | 256 each | `session.rs:123`, `:241-242` | no, 16 MB frames (R10-12) |
| SDP taken | 512 kB per description | `voice.rs:39`, `:236`, `:258` | number of offers unbounded (R10-2) |
| HTTP head | 16 kB (+ one 4 kB read) | `http.rs:19`, `:172` | yes |
| HTTP body | caller's `max_body` | `http.rs:239`, `:255`, `:320` | yes, checked before every read |
| HTTP chunk-size line | 1 kB | `http.rs:21`, `:303` | yes |
| HTTP time | caller's `within`, whole exchange | `http.rs:126-128` | yes |
| Identity file | 4096 bytes | `identity.rs:45`, `:102` | yes |
| Error text from a server | 200 bytes | `error.rs:305`, `http.rs:114` | yes |

## 4. Missing tests

`core/tests/hostile.rs`:

- Oversized fields in kept frames: `message`, `history`, `member`,
  `voice_state` (`viewers`) and `file_changed` with 1 MB fields. `State`
  must stay within a stated byte bound (R10-1).
- A `history` or `message` carrying more than 64 reactions, or too-long emoji
  (R10-3). Today only `reaction` frames are tested
  (`reactions_on_a_message_have_an_end`).
- Repeated `voice_offer`s with fresh ICE candidates (R10-2), and offers with
  more than 512 m-lines of no known source (R10-4). Today
  `a_voice_connection_a_server_breaks_ends_alone` covers only a broken
  answer, an early offer and a long `voice_closed`.
- `Call::leave` and `Call::signal` while both call queues are full (R10-5,
  R10-6).
- The same `eph` passed on again after its `ttl` (R10-7).
- HTTP: `core/src/http.rs` has unit tests over a byte slice only. There is no
  test against a socket that answers slowly (one byte a second, so `within`
  ends it), that answers with a redirect (`3xx` must come back as a status,
  not be followed), that never ends a chunked body, or over TLS with a
  certificate that does not match.

`core/tests/damaged.rs`:

- Damaged frames are only parsed (`damaged_frames_are_refused_or_read_never_more`,
  `damaged.rs:209-243`). Those that parse are never passed through
  `session::check` (not public, but its effect can be reached through a
  `Session` against the test server of `hostile.rs`) or `State::apply`. Taking
  every damaged frame that parses into a `State` built from the `ready` in
  `frames()` would test that applying never panics on unknown ids, duplicate
  ids, out-of-order `seq`, deletes of unknown messages and the like.
  Reading the code, I found no panic in `State::apply` for any of these, but
  nothing tests it.
- No damaged description has more candidates or m-lines than an honest one.
  The 1500 damaged descriptions are byte-level damage to the honest
  `honest()` output, so they are about the same size.

## 5. Checked and upheld

- **State, consistency.** Unknown channel ids: messages, pages, edits,
  reactions and file changes for a channel or message that is not known
  change nothing (`state.rs:269`, `:288`, `:414-420`). Duplicate ids: `insert`
  replaces by id (`:433-439`). Out-of-order or duplicate `seq`:
  `partition_point` keeps order, and nothing indexes by `seq`. Deletes or
  reactions of unknown things are no-ops. Taking back a reaction never goes
  below zero (`:471-478`), and counts saturate (`:462`). `trim`/`trim_newest`
  use `saturating_sub` (`:443`, `:450`). The `drain` in history (`:311`) runs
  only when `len > MAX_LOG`. No indexing on server data, no `unwrap`.
- **State, identity of the server.** A `ready` or `server` frame for another
  server or user is ignored (`state.rs:182`, `:190`), as well as refused as
  forged in `session::check` (`session.rs:903-911`). Edits are checked against
  the held author (`state.rs:357`).
- **History pages** larger than the log are cut before they are inserted
  (`state.rs:296-313`), so one 16 MB page costs at most 2000 inserts. Tested
  by `a_huge_page_of_history_is_taken_in_soon`.
- **Ephemeral checks.** The signature covers server, channel, id, ts, ttl,
  meta and content (`verify.rs:100-111`). `fresh` uses saturating arithmetic
  and refuses ttl outside 10 s to 1 day (`ephemeral.rs:45-50`, tested at the
  extremes). `files` is strict: only known keys, size > 0, total ≤ 8 MB with
  `checked_add`, no duplicate hash, safe names. `Incoming` takes pieces only
  in order, refuses one that is empty, not base64, larger than 192 kB or
  longer than the signed size, and checks the SHA-256 against the signed
  hash before handing out bytes; a broken file lets go of its bytes. The
  ephemeral messages are **not encrypted**: as the doc says (Encryption
  table, gap 19), they are TLS only. So there are no nonces or keys to
  reuse, and "ephemeral crypto" here is signature plus freshness, which
  hold.
- **Voice.** Every call into the engine is inside `catch_unwind`
  (`voice.rs:177`, `:557-565`, `:328`, `:511`). An engine failure ends only
  that `Voice` (`fail`, `:546-553`), once. A dead `Voice` refuses everything
  quietly. Sizes are checked before parsing (`:236`, `:258`). An offer
  before the answer ends the call (`:254`). Screen slot ids from the server go
  through `Mid::from`, which truncates to 16 bytes and replaces non-ASCII
  (`str0m src/rtp/id.rs:51-60`), so long or odd slot names cannot panic.
  `MediaTime::rebase` uses `i128` (`str0m src/rtp/mtime.rs:264-270`), so
  `took` cannot overflow there. Datagrams from anyone go through
  `rtc.accepts` first (`:299`). A receive error ends nothing (`:806-810`).
  The connect timeout is 20 s (`:796-799`). Media that finds the event queue
  full is dropped (`:784-785`). `voice_closed` reasons are cut to 100 bytes
  (`:672`). The tests `damaged_session_descriptions_end_the_call_and_nothing_else`
  and `a_voice_connection_a_server_breaks_ends_alone` cover this.
- **Jitter buffering** is not done in the core. Audio and video are handed on
  as they come, with `contiguous` and `time`. The only buffering is str0m's
  (R10-4).
- **HTTP.** One request per connection, `Connection: close`,
  `Accept-Encoding: identity`, no redirects followed, no cookies. The path
  is checked to be absolute, printable, ≤ 2048 bytes and not
  protocol-relative (`http.rs:91-97`). The content type sent is checked for
  CR/LF (`:108-112`). The head is ≤ 16 kB, and each line must be a header.
  Two different `Content-Length`s are refused. The body is bounded before
  every read on all three paths (length, chunked, until close), and the chunk
  size uses `saturating_add`. The whole exchange (DNS, TCP, TLS, request,
  answer) has one deadline (`:126-128`). TLS uses the webpki roots plus the
  caller's own (`tls.rs`). The server's `Content-Type` is passed on as a
  lowercase base of at most 128 bytes, and the doc and `ephemeral::File.mime`
  say to tell by the bytes.
- **Identity.** Import is bounded at 4096 bytes. It requires `type` and `v` to
  match, takes exactly 64 hex digits, and cleans the name like the web
  client. `Debug` never prints the secret (tested). The key comes from
  `getrandom`, and a failure there is `Error::Random`, not a panic. Ed25519
  as the identity, with no derivation: the seed *is* the key, as in the web
  client.
- **Identity on disk** is not the core's: it writes nothing. The native client
  writes `identity.json` with mode 0600, also over an existing file, syncs it,
  and renames it into place (`native/src/store.rs:663-695`). It refuses an
  unreadable or oversized file instead of making a new key over it
  (`store.rs:333-343`, `:630-645`).
- **Address parsing** refuses user info, odd hosts, unclosed brackets and
  addresses over 300 bytes (`address.rs:22-74`). `damaged.rs` covers it.
- **Every server frame kind** is in the `frames()` list of `damaged.rs`
  (checked against `wire::Frame`).

## 6. Open questions

1. Does str0m require every earlier m-line to be present in each later offer?
   If it does, the number of m-lines is bounded by what fits in 512 kB of SDP
   (several thousand), not by `MAX_TRACKS`. If it does not, the m-lines can
   grow across offers like the candidates in R10-2. Not verified.
2. Does str0m's reordering timeout keep its depacketizing buffers small
   for packets that never complete a frame, or do they stay at 4096 packets
   per buffer? This decides whether R10-4 is about megabytes or gigabytes.
3. Should `State` refuse oversized fields (drop the message) or cut them? Cutting
   breaks `verified`, so I suggested dropping. The web client's choice
   should be the same.
4. Should the core give a "show until" for ephemeral messages (R10-7), or is
   that left to each client? The web client's behaviour was not checked in
   this review.
5. `Frame::Channel` with an empty `can` keeps the old permissions
   (`state.rs:219-227`). It is intended, but it means a server cannot take a
   permission away with a `channel` frame alone, only with `ready`. Is that
   what the server does?
