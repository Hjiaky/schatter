# Review 22: fuzzing what the core reads

Area: everything `core/` parses from a server, a network or a file. The
rule held against it (CLAUDE.md, "The core trusts no server"): *"nothing
a server, a network or a file sends may panic, hang or grow without end;
what goes wrong is an `Error` or a closed session."* No production code
was changed. The targets, the seed and reproduction programs and the
minimised inputs are in `fuzz-core/`.

## 1. Setup

- `rustup toolchain install nightly` and `cargo install cargo-fuzz --locked`
  (cargo-fuzz 0.13.2) both worked; nothing had to fall back to stable.
- `fuzz-core/` is its own crate with an empty `[workspace]`, so the
  repository's workspace and its checks are untouched. Its `Cargo.lock`
  starts as a copy of the root one, so the core is fuzzed with the
  dependency versions it ships with.
- Build: `cargo +nightly fuzz build --fuzz-dir fuzz-core -O`. That is release
  mode with `overflow-checks = true` (as in the repository) and libFuzzer's
  debug assertions. Parsers that reach C or `unsafe` code (str0m, rustls,
  the HTTP path) ran under AddressSanitizer. The two slow stateful targets,
  which are pure safe Rust over `serde_json`, ran with `-s none`.
- Seeds: `cargo +nightly run --example seeds` (from `fuzz-core/`) writes
  three seed sets: the 48 frames of `core/tests/damaged.rs` (copied
  verbatim into `fuzz-core/src/seeds.rs`), an honest SDP answer and offer
  made with str0m as `damaged.rs` makes them, and a few addresses and
  identity files. The structure-aware targets start from an empty corpus.
- Runs: `-fork=1 -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1
  -rss_limit_mb=4096 -timeout=25`, on 4 cores, four targets at a time.
  When a check had found its bug, it was switched off with
  `FUZZ_SKIP=name,…` (see `fuzz-core/src/lib.rs`), so the fuzzer could look
  past it. The long runs skipped `channel_twice,dm_twice,emoji_bound,
  reactions_bound` (R22-2, R22-4).
- Run a target: `cargo +nightly fuzz run --fuzz-dir fuzz-core -O <target>`.
  Run a reproduction: `cargo run --release --example repro -- <name>` from
  `fuzz-core/`, with plain `cargo run` and no libFuzzer.

The targets (`fuzz-core/fuzz_targets/`):

| Target | Entry point | Kind |
|---|---|---|
| `frame_parse` | `wire::Frame::parse`, then `Ready::mend`, `Member::mend`, `Item::sound`, `ephemeral::files`/`fresh`, `State::apply` twice | bytes, seeded with damaged.rs |
| `state_seq` | `State::new` + `State::apply` over a sequence of up to 64 operations, each one frame or a bulk of them (up to 5000 messages per page, 2500 channels, 12 000 DMs, 5000 members) | structure-aware (`arbitrary`) |
| `session_seq` | a whole `Session` over a real WebSocket on 127.0.0.1. A script plays the server: honest handshake, a `ready` the fuzzer fills, the `table_join`s the client sends, then up to 48 frame specs (tables, table data, cases, case_opened, pokes, eph, messages, reactions signed by real keys or forged, `ready` again, members with cards and skins, garbage, raw text), then close | structure-aware |
| `http_response` | `http::get` against a TCP server on 127.0.0.1 that writes the fuzzer's bytes in pieces of its choosing, then closes | structure-aware |
| `address_identity` | `Address::parse` (with a roundtrip through `host_header`), `Identity::import` (and export/import), `Identity::from_secret_hex` | bytes |
| `ephemeral_files` | `ephemeral::files(meta)`, then `Incoming::take` with honest, misplaced and arbitrary pieces, and `ephemeral::fresh` at any clock | structure-aware |
| `verify_sigs` | every function of `verify` with arbitrary fields, and with fields honestly signed by a known key (then changed) | structure-aware |
| `voice_sdp` | `Voice::new`/`join_offer`, then `answer`, `offer` (with and without screen slots), `receive` from the server's address and from anyone, `tick`; `poll` drained after each step | bytes split at `\n%%\n`, seeded with an honest exchange |

What each target checks, beyond "no panic, no hang, no OOM":

- **`state_seq`**, after every operation (`check_state`):
  - every bound of `state.rs` holds: channels, DMs, members, voice,
    `MAX_LOG`, `MAX_REACTIONS`, `MAX_EMOJI`;
  - no channel or DM is listed twice, and channels stay sorted;
  - each log is sorted by `seq`, holds each id once and only its own
    channel's messages, and belongs to a known channel;
  - the server's and my own id never change;
  - for single frames, `apply`'s `Changed` is never false where the state
    did change, and no frame takes more than 500 ms;
  - at the end, the bytes held are at most 4 × the bytes sent + 1 MB
    (amplification).
- **`session_seq`**, on every event that comes out:
  - table frames are only for tables joined and are sound; table data comes
    from someone seated, with 1 to 4096 bytes;
  - `cases` frames add up against a model of the shelf (drop held, add not
    held and sound, at most `MAX_ITEMS`, worn held, `by` and `gained`
    sound), and `case_opened` is sound;
  - pokes, ephemeral messages and reactions that are passed on verify;
    ephemeral messages are fresh; `verified` is right on messages;
  - `ready` and `member` are mended;
  - errors and reasons are short;
  - no more than one event per frame, plus the end;
  - `Closed` comes within 10 s of the server closing, never as `Silent`;
  - every frame is applied to a `State`, which is checked as above.
- **`http_response`**: the body is never longer than `max_body`, and a
  connection the server has closed never ends in `Timeout`.
- **`ephemeral_files`**: at most 10 files and 8 MB; what is held never
  passes a file's signed size; a whole file has the signed size and hash.
- **`voice_sdp`**: `poll` comes to rest within 10 000 calls; a call that
  refused something says `Closed` exactly once; reasons are at most
  210 bytes. Panics that str0m raises and the core's `guarded` catches are
  by design (architecture, rule 1). The target installs a silent panic hook
  so that only a panic that escapes the guard aborts.

## 2. Findings

No input made the core panic, hang inside a parser or run out of memory.
That held for libFuzzer in every target and for the 4 GB RSS limit. Six
findings, all from the stateful side (`State`) and from bounds the core
promises:

| ID | Severity | Where | What | Found by |
|---|---|---|---|---|
| R22-1 | medium | `core/src/state.rs:20-28`, `:274-279`, `:314-316` | The state is bounded in messages, not in bytes: 2000 messages per log, up to 12 000 logs, each message as large as a 16 MB frame | `state_seq` (amplification check, by reading); confirmed by `repro log-bytes` |
| R22-2 | low | `core/src/state.rs:276`, `:315` (`insert`) | A message's own `reactions` are kept as the server sent them: any number, any length, empty | `frame_parse` (`emoji_bound`), `state_seq`; confirmed by `repro reactions` |
| R22-3 | medium | `core/src/state.rs:368-378` (`purged`), `:128-131` (`ready`) | A 40-byte `purged` frame costs O(logs × DMs) string comparisons: about 0.16 s with 2000 channels and 10 000 DMs; a `ready` again, about 0.21 s | by reading, then `repro purged` (`state_seq`'s bulk is too small to fill 12 000 logs) |
| R22-4 | low | `core/src/state.rs:107`, `:118` | A `ready` that lists a channel or a DM twice is kept as it is: the state shows both, and a later `channel` frame updates only the first | `state_seq` (`channel_twice`, `dm_twice`), minimised; confirmed by `repro twice` |
| R22-5 | info | `core/src/address.rs:17`, `:24-26` | The 300-byte bound counts the whole text, scheme and spaces included: a host of 293 to 300 characters is read without a scheme and refused with one, and hosts longer than DNS's 253 are read | `address_identity` (roundtrip) |
| R22-6 | info | `core/src/session.rs:971-975` | Every message of a `history` or `messages` frame is verified as it arrives. With a valid-looking key and signature, a 16 MB frame of small messages is on the order of 10⁵ signature checks | by reading; not measured |

### R22-1: the log is bounded in messages, not in bytes

- **Severity:** medium.
- **Where:** `core/src/state.rs:20` (`MAX_LOG`), `:26-28`
  (`MAX_MEMBERS`, `MAX_CHANNELS`, `MAX_DMS`), `:274-279` (a message goes
  into its log whole), `:314-316` (each message of a page likewise).
- **Minimised input:** 400 frames
  `{"t":"message","m":{"seq":N,"id":"msg…N","channel":"c0","author":…,"content":"x"×4 MiB,"ts":N,"at":N,"sig":"ab"}}`
  for a known channel `c0`. Plain reproduction:
  `cargo run --release --example repro -- log-bytes` prints
  `400 messages of 4 MB in one channel: 400 kept, RSS 6 MB -> 1623 MB`.
- **Explanation:**
  - Every count in the state has an end. The content, meta, files and
    reactions of a message do not: each is bounded only by the 16 MB frame.
  - So the state's bound is about 12 000 logs × 2000 messages × 16 MB.
    That is far more than any machine has. In practice a server can make
    a client hold as much as it cares to send: a few GB in one channel is
    enough to end a desktop client.
  - The server holds senders to `limits.content` (4000) and `limits.meta`
    (4096). The core takes `limits` from the same server, so it cannot
    lean on them; it needs bounds of its own, as `wire::MAX_ITEMS` is one.
  - This is growth the core keeps, not growth on the wire. `state_seq`'s
    "amplified" check (bytes held ≤ 4 × bytes sent) never fired: the
    state never holds more than it was sent. What is missing is an end
    independent of what is sent.
- **Rule broken:** *"nothing a server, a network or a file sends may … grow
  without end"* (CLAUDE.md), and the architecture document's *"Everything
  has an end."*
- **Suggested fix:** a core bound on what one message may carry, like
  `MAX_ITEMS`. For example 64 kB of content, 64 kB of meta and
  `files_per_msg`-like 32 files. A message over it is replaced by a
  placeholder (its id, seq, author, `verified = false`) or dropped and
  reported as `Event::Unreadable` in `session::check`. Then
  `MAX_LOG × logs` really is a bound. Alternatively, bound the bytes of a
  log rather than its count.
- **Suggested test (`core/tests/hostile.rs`):**
  `a_message_larger_than_any_server_sends_is_not_kept`. Send one
  `message` with 1 MB of content, then a page of history with one such
  message. Assert that the event is `Unreadable` (or that the kept content
  is within the bound), and that a `State` fed both holds less than the
  bound.
- **Line for the frames of `core/tests/damaged.rs`:**
  `format!(r##"{{"t":"message","m":{{"seq":3,"id":"msg0000000000000002","channel":"c1","author":"{user}","content":"{}","ts":5,"at":6,"sig":"{sig}"}}}}"##, "x".repeat(70_000)),`

### R22-2: a message keeps the reactions the server gave it

- **Severity:** low. It is part of R22-1 and breaks a promise in the
  architecture document.
- **Where:** `core/src/state.rs:276` and `:315`. `insert(log, m.clone())`
  keeps `m.reactions` as they are. `MAX_REACTIONS` and `MAX_EMOJI` are
  applied only in `react` (`:455-458`), to `reaction` frames.
- **Minimised input** (`fuzz-core/found/frame_parse-emoji-min`):

  ```json
  {"t":"history","channel":"c1","messages":[{"seq":3,"id":"","channel":"c1","author":"","content":"","ts":5,"at":6,"sig":"","reactions":[{"e":"","n":2}]}]}
  ```

  An empty emoji is kept. With `repro reactions`, one `message` with 10 000
  reactions of 204 bytes prints
  `kinds of reaction kept on one message: 10000 (MAX_REACTIONS = 64), longest 204 bytes (MAX_EMOJI = 64)`.
- **Explanation:**
  - The architecture document says the log holds messages *"each with at
    most 64 kinds of reaction"*, and `state.rs:30` says *"one that sends
    more has the rest left off"*. That holds only for reactions that arrive
    one by one.
  - A message that arrives with its counts (live or in a page) keeps them
    all: empty, over-long, or the same emoji twice. `react` then finds only
    the first of two equal emoji.
  - An honest client shown such a list draws whatever the server says.
- **Rule broken:** *"nothing a server … sends may … grow without end"*,
  and *"Do not pass on what would mislead or break an honest client"*
  (applied to the core, which the architecture document holds to what the
  server holds a client to).
- **Suggested fix:** in `insert`, or once in `session::check` for
  `Message`/`History`/`Messages`:
  - drop reactions whose `e` is empty or longer than `MAX_EMOJI`;
  - drop an `e` already seen;
  - truncate to `MAX_REACTIONS`.
- **Suggested test (`core/tests/hostile.rs`):**
  `reactions_on_a_message_have_an_end` already exists for `reaction`
  frames. Extend it, or add `the_reactions_a_message_brings_have_an_end`:
  a `message` with 100 distinct reactions, one empty, one 65 bytes and one
  twice. Assert that the state keeps 64 at most, no empty or long one, and
  no emoji twice.
- **Line for `damaged.rs`:**
  `format!(r##"{{"t":"message","m":{{"seq":3,"id":"msg0000000000000003","channel":"c1","author":"{user}","content":"x","ts":5,"at":6,"sig":"{sig}","reactions":[{{"e":"","n":1}},{{"e":"{}","n":1}},{{"e":"a","n":1}},{{"e":"a","n":2}}]}}}}"##, "e".repeat(200)),`

### R22-3: a frame of a few bytes that costs a fraction of a second

- **Severity:** medium (CPU; a hang made of many small frames).
- **Where:**
  - `core/src/state.rs:368-378`: for every log, `purged` scans every DM
    to skip conversations, i.e. `dms.iter().any(...)` inside
    `for (channel, log) in &mut self.logs`.
  - `core/src/state.rs:128-131`: `ready` does the same with
    `channels.iter().any(...) || dms.iter().any(...)` inside
    `logs.retain`.
- **Input:**
  1. A `ready` with 2000 channels and 10 000 DMs (about 1 MB, under every
     bound).
  2. One `message` in each of them, so that there are 12 000 logs.
  3. Then any number of
     `{"t":"purged","user":"00","since_seq":0}` (40 bytes).

  Reproduction: `cargo run --release --example repro -- purged` prints
  `a purged frame of 40 bytes takes 159.391327ms each` and
  `a ready again with 12000 logs takes 210.954228ms each`, in release
  mode on an idle machine of this container.
- **Explanation:**
  - 12 000 logs × 10 000 DMs is 1.2 × 10⁸ string comparisons for a 40-byte
    frame. A server that sends ten a second keeps a core of the client
    busy without end.
  - `State::apply` runs in whoever keeps the state, usually the UI thread
    of the program around the core, so it is that thread that stalls.
    Meanwhile the session's queue of 256 events fills, and then the
    session stops reading from the server until that thread catches up.
    Nothing in the core notices, since the frames do arrive.
  - `state_seq` holds every single frame to 500 ms, but its bulk
    operations do not fill 12 000 logs, so the fuzzer did not reach this.
    It was found by reading and confirmed by the reproduction.
- **Rule broken:** *"nothing a server … sends may … hang"*, and the
  architecture's *"Nothing waits for ever."*
- **Suggested fix:** build a `HashSet<&str>` of the DM channels once per
  `purged` frame. Likewise in `ready`, of channel and DM ids before
  `logs.retain`. Or keep a `dm: bool` in each `Log`. Both make the frame
  linear in the logs.
- **Suggested test (`core/src/state.rs` unit test, or
  `core/tests/hostile.rs`):** `a_purge_costs_no_more_than_the_logs_it_reads`.
  Build the state above, then apply 50 `purged` frames, and assert that
  this takes under, say, 1 s in debug.
- **Line for `damaged.rs`:** none; the frame itself is well formed (it is
  in the list already: `{"t":"purged",…}`).

### R22-4: a channel or a conversation listed twice

- **Severity:** low.
- **Where:** `core/src/state.rs:107` (`self.channels = ready.channels`) and
  `:118` (`self.dms = ready.dms`). Members and voice go through a
  `BTreeMap` and are de-duplicated; channels and DMs are not.
- **Minimised input** (`fuzz-core/found/state_seq-dm-twice-min`, as
  `cargo fuzz fmt` prints it): `[Ready { channels: [], dms: [0, 0], … }]`,
  i.e. a `ready` with `"dms":[{"channel":"c0",…},{"channel":"c0",…}]`.
  Reproduction: `repro twice` prints
  `channels: [("c0", "one", Text), ("c0", "two", Voice)]` and, after a
  `channel` frame for `c0`, `[("c0", "renamed"), ("c0", "two")]`.
- **Explanation:**
  - The same id can be shown as two channels of different kinds, or two
    conversations with different peers. Every lookup (`channel`,
    `knows_channel`, `Frame::Channel`, `Frame::Dm`) takes the first; a
    UI that lists `channels` draws both.
  - A `channel_deleted` removes both. Nothing panics.
  - The server never does this. A server that does should not be believed
    twice.
- **Rule broken:** *"Do not pass on what would mislead or break an honest
  client"*.
- **Suggested fix:** in `State::ready`, keep the first of each id (a
  `HashSet` while taking them in) for channels and DMs. Or refuse a
  `ready` with ids twice in `Ready::mend` / `session::check`, as the cases
  of a `ready` already are.
- **Suggested test (`core/tests/hostile.rs`):**
  `a_ready_cannot_list_a_channel_twice`. Send a `ready` with `c0` twice
  and a DM `d` twice; assert that `State::new(ready)` has one of each.
- **Line for `damaged.rs`:**
  `format!(r##"{{"t":"ready","me":{member},"server":{server},"channels":[{channel},{channel}],"dms":[{{"channel":"d","peer":"{user}"}},{{"channel":"d","peer":"{user}"}}]}}"##),`

### R22-5: the length of an address counts its scheme

- **Severity:** info.
- **Where:** `core/src/address.rs:17`, `:24-26`.
- **Minimised input:** a host name of 296 letters:
  `aaaa…a` (296) parses, `https://aaaa…a` does not ("too long"). Found by
  the roundtrip check in `address_identity`. That target's own handling of
  this case was then fixed: three crashes were of the harness and were
  discarded.
- **Explanation:**
  - No host name over 253 characters resolves, so nothing is reached
    that should not be. But the same server is "too long" or not depending
    on whether the scheme is typed.
  - A 300-character host is also passed on to the resolver.
  - A person, not a server, gives an address, so this is not a hostile
    path.
- **Rule broken:** none strictly. Noted for consistency with "Check every
  field … length".
- **Suggested fix:** check the host's length (≤ 253) after taking it
  apart, as well as the whole text.
- **Suggested test:** in `damaged_identities_and_addresses_are_refused`,
  assert that `Address::parse(&"a".repeat(254))` is an error.
- **Line for `damaged.rs`:** none (addresses are not frames).

### R22-6: every message of a page is verified as it arrives

- **Severity:** info. Not measured.
- **Where:** `core/src/session.rs:971-975`.
- **Explanation:**
  - A `history` or `messages` frame of 16 MB holds about 10⁵ short
    messages. Each is put through `verify::message`.
  - With a 64-hex author and a 128-hex signature, the check does the full
    point decompression and verification, roughly tens of µs each.
  - That is seconds of CPU per 16 MB frame: bounded and linear in what is
    sent, so not a breach. It is the next most expensive thing a server
    can ask per byte after R22-3.
- **Suggested fix:** none required. If the bound of R22-1 is added, a page
  could also be cut to `MAX_LOG` messages before verifying, as
  `state.rs:305` already cuts it before inserting.

## 3. Coverage per target

Coverage is libFuzzer's edge count (`cov`) and feature count (`ft`) at the
end of the run, over the whole binary (core, serde_json, str0m, tokio…).
All runs used fork mode. The corpora that grew (about 60 MB) are not
committed; `fuzz-core/found/` holds the minimised inputs, and the seeds
can be written again with the `seeds` example.

| Target | Sanitizer | Time | Executions | cov / ft | Corpus | Crashes / timeouts / OOMs |
|---|---|---|---|---|---|---|
| `frame_parse` | ASan | 5 min + 45 min | 48.4 M | 10 617 / 24 555 | 4856 | 1 (R22-2); 0 after skipping it |
| `state_seq` | none | 3 min + 75 min | 314 k | 3 026 / 11 705 | 1025 | 1 (R22-4); 0 after skipping R22-2/R22-4 |
| `session_seq` | none | 35 min | 684 k | 5 200 / 17 040 | 1113 | 0 |
| `voice_sdp` | ASan | 25 min | 92 k | 17 939 / 62 884 | 1430 | 0 |
| `http_response` | ASan | 22 min | 5.4 M | 1 219 / 2 222 | 128 | 0 |
| `address_identity` | ASan | 18 min + 22 min | 52.8 M (last run) | 2 249 / 6 782 | 1902 | 3 of the harness (R22-5), then 0 |
| `ephemeral_files` | ASan | 22 min | 7.7 M | 1 829 / 8 334 | 1300 | 0 |
| `verify_sigs` | ASan | 22 min | 3.2 M | 1 290 / 1 866 | 101 | 0 |

Notes:

- **`state_seq`** is slow: 40 to 100 executions a second. Its operations
  reach every bound of `state.rs` (one input in sixteen draws a bulk past
  it), and each frame goes through `serde_json` and `Frame::parse`, as from
  a server.
  - What it did not reach: 12 000 logs at once (R22-3), and
    `MAX_MEMBERS` = 200 000. Its bulk stops at 5000 members a step. That
    bound is the same `len() < MAX_MEMBERS` check as the channel bound,
    which it did reach.
  - Its `Changed` check never fired: no frame changed channels, DMs,
    members, voice, the server or a log without saying so.
- **`session_seq`** reaches all of `session::check`, `Shelf` and `Tables`.
  - Its server is honest in the handshake: the handshake against a lying
    server is covered by `hostile.rs`, and a fuzzed handshake would mostly
    fail at the signature.
  - It reached tables at their bound (16), table data that is too long or
    is not base64, cases up to `MAX_ITEMS` (a bulk of 1500 adds), and
    pokes, ephemeral messages and reactions both signed and forged.
- **`voice_sdp`** reached deep into str0m's SDP parser and negotiation:
  the highest edge count of all. No panic escaped `guarded`, and `poll`
  always came to rest.
- **`http_response`** reached every branch of `read_response` and
  `read_chunked`. Bodies never exceeded `max_body`; a closed connection
  never timed out.

## 4. Targets not written, and why

- **The handshake against a fuzzed server** (`Session::connect` with
  arbitrary `challenge`/`ready`). Hand-written cases in `hostile.rs`
  (`a_server_has_to_prove_its_key`, `a_handshake_that_goes_wrong_ends`)
  cover it, and `next_frame` is bounded by `HANDSHAKE_NOISE` and a
  timeout. A target would mostly fail at the proof. A permanent one would
  be `session_seq` with the challenge also taken from the input.
- **TLS** (`core/src/tls.rs`): rustls, already fuzzed upstream; the core
  only configures it.
- **The WebSocket layer** (tokio-tungstenite framing, the 16 MB
  `MAX_FRAME`): a dependency. `session_seq` sends text frames through it.
  Binary, ping and close frames are only exercised by `hostile.rs`.
- **`voice::Call`** (the task around `Voice`, `Call::signal`): it needs a
  session and a UDP socket. `voice_sdp` fuzzes the state machine it drives.
  `Call::signal` only queues (with `try_send`).
- **Media on a connected call** (RTP/RTCP after ICE and DTLS): `voice_sdp`
  sends datagrams, but without a DTLS handshake str0m drops them before
  media. A target would need a scripted str0m peer that completes ICE and
  DTLS; that is the str0m fuzzers' ground.
- **`http::put`**: the same `read_response` as `get`; the request side is
  the core's own text, checked by `check_path`.
- **Private parsers** (`http::read_response`/`read_chunked`,
  `session::check`, `Shelf`, `Tables`) are reached through their public
  entry points (`http::get` over TCP, `Session` over a WebSocket). That
  costs speed (4500 and 300 executions a second). A permanent target would
  want them `pub` behind a `fuzzing` feature or `#[cfg(fuzzing)]`, for
  example `pub fn read_response<S: AsyncRead>(…)` and
  `pub fn check(server_id, me, frame, now, &mut Shelf) -> Event`.
- **`native/`**: out of area (its own review).
