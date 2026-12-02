# Review 21: fuzzing what the server parses from clients

Scope: everything the server reads from client bytes. That covers frames
(`server/src/proto.rs`), login and every request handler (`server/src/ws.rs`,
`server/src/auth.rs`), the signed strings (`proto/src/lib.rs`), HTTP paths,
headers, Range and uploads (`server/src/web.rs`, `server/src/files.rs`), file
sniffing (`server/src/media.rs`), SDP (`server/src/voice.rs` through `str0m`),
and table input (`server/src/tables.rs`).

The rule tested is the one from `CLAUDE.md`:

> Never index, `unwrap` or do unchecked arithmetic on client input. A
> failure ends the request, never the process.

**Result.** Six targets ran for about 9.5 CPU-hours, about 1.36 billion
executions in all. Most of those are the cheap byte-level targets. About 1.3
million were full scripted sessions against a real server, and 2.2 million
were HTTP requests against its router. Nothing failed in server code: no panic in any thread (contained
panics included), no hang, no out-of-memory, and no broken invariant from
the checks the targets add. The findings below are therefore all *info*.
Section 3 says how much of each file was actually reached, and section 4
lists what was not fuzzed. Production code was not changed.

## 1. Setup

- **Toolchain:** `rustc 1.102.0-nightly (75a3786af 2026-11-30)`, `cargo-fuzz
  0.13.2`, libFuzzer through `libfuzzer-sys 0.4.13`, `arbitrary 1.5`. Builds
  use `cargo +nightly fuzz build -O -a --sanitizer none`. `-a` keeps debug
  assertions and with them overflow checks, as the server's own release
  profile does (`overflow-checks = true`). No sanitizer is used because the
  server has no `unsafe` of its own, and the targets look for panics, hangs
  and broken invariants, which need none. It also runs several times faster.
- **Crate:** `fuzz/` is its own crate in its own workspace, not a member of
  the repository's, so `cargo test --workspace` neither builds it nor needs
  nightly. How to run it, reproduce a crash and measure coverage is in
  `fuzz/README.md`. In short:

  ```sh
  python3 fuzz/seeds/make_seeds.py          # seeds: one frame of every type
  cd fuzz && cargo +nightly fuzz build -O -a --sanitizer none
  ./run.sh session 3000 2                   # target, seconds, jobs
  SCHATTER_FUZZ_TRACE=1 target/x86_64-unknown-linux-gnu/release/session <file>  # every frame in and out
  ```

- **Machine:** 4 cores, with 3 or 4 fuzzing processes running at a time.

### Targets

| target | input | reaches |
|---|---|---|
| `session` | a script of up to 40 ops. Each op is one frame from the owner or from a member of a real server running in the process. Frames are **structure-aware**: every `ClientMsg` and every `Action` inside `act`, each field either valid, of the wrong JSON type, or missing. Values are hostile: strings up to 256 kB, a table of unicode edge cases (RLO, ZWJ, BOM, U+2028, combining marks, keycaps, U+10FFFF), `i64::MIN`/`MAX`, `u64::MAX` and `u64::MAX+1`, `1e400`, `NaN`, numbers as text, `null`, arrays and objects nested up to 65,535 deep, duplicate keys, a second `t`, unknown keys, dropped keys, and the whole frame wrapped in an array. Signatures are **correct** unless the op asks for a bad one or one over another `ts`. Pictures and sounds have real headers and hostile sizes; JPEGs come with chains of segments. SDP is the Chrome fixture with line edits (delete, duplicate up to 50 times, replace, cut, swap a token, swap a number for an extreme one), the server's own last offer edited into an answer, or raw text. | `ClientMsg` deserializing, every handler in `ws.rs` (including `check_meta`, `check_eph_meta`, `check_file`, `check_image`, `check_card`, `check_sound_file`, `check_content`, `is_emoji`, `clean_name`, `check_color`, `check_reason`), `app.rs`, `db.rs`, `cases.rs`, `ephemeral.rs`, `tables.rs`, and the voice engine through `voice_join`, `voice_sdp`, `screen_*` |
| `http` | an HTTP request built from parts: method, one of the routes, path parameters, query, a structured `Range` (`a-b`, `-n`, `a-`, several ranges, values around the file size, negative numbers, `u64::MAX+1`, text), `X-Forwarded-For`, up to 16 arbitrary headers, and a body. The server holds a real 3,000-byte file that is uploaded and attached to a message, so a download with a **live key** reaches `byte_range`. Uploads use **real tickets** opened for the input. | `web::router`, which covers `download`, `byte_range`, `content_disposition`, `upload`, `files::Tickets::{reading, put}`, `avatar`, `desktop`, `static_file` and `info` |
| `client_frame` | raw bytes as a text frame | `serde_json::from_str::<ClientMsg>` exactly as `ws::next_frame` calls it, `::<Action>` as `act` calls it, `ChannelKind::parse`, `Role::parse` |
| `media` | raw bytes | `media::{audio, probe, kind, inline}`, which is everything sniffed from avatars, cards, sounds and uploads, both whole and as the 64-byte head the upload path looks at |
| `proto_strings` | structured: a key and arbitrary strings and numbers | every `*_payload` function, `verify`, `is_hex`, `valid_id`, `screen_stream_{id,user}`, `dm_channel_id`, `base64url` |
| `sdp` | an offer or answer, raw or as line edits of the fixture | `SdpOffer`/`SdpAnswer::from_sdp_string`, `accept_offer` on an `Rtc` built exactly as `Engine::join` builds one, and `accept_answer` on an offer that `Rtc` made itself |

### Checks besides "no panic"

- **session:**
  - every frame the server sends is valid JSON;
  - no error text is longer than 303 bytes (`MAX_ERROR_LEN` plus `…`);
  - no `ref` is longer than 64 bytes;
  - no script takes longer than 20 s of real time (watchdog), and no unit
    longer than 30 s (libFuzzer `-timeout`).
- **http:**
  - a body is never longer or shorter than its `Content-Length`, except for
    `HEAD`;
  - a 206 carries a `Content-Range` with `a ≤ b < total` that agrees with
    `Content-Length`;
  - no request takes longer than 10 s.
- **client_frame:** an `Action` that parses survives parse → serialize →
  parse → serialize unchanged.
- **media:** `kind` agrees with `probe` and with `inline`.
- **proto_strings:**
  - a signature over a payload verifies, and fails once one byte of the
    payload is flipped;
  - an upper-case key is refused;
  - `screen_stream_user(screen_stream_id(u)) == u`, an id is at most 64
    characters, and only one spelling of an id names a user;
  - `dm_channel_id` is symmetric and 24 hex digits;
  - `message_payload_v2` and `act_payload` are injective under the server's
    field rules (no newline in any field but the last).
- **sdp:** the answer the server would send parses again.

### How the server targets work

- **One server per process.** It is started on the first input. The owner
  claims it and invites a member. Each input connects both afresh and sends
  its frames.
- **Knowing when an input is done.** On each connection the harness then
  sends a request that always fails and names itself (`file_begin` into a
  channel that does not exist), and reads until that error arrives.
  Requests on a connection are handled in order, so everything before it
  has been dealt with.
- **Waiting for voice.** After `voice_join` or `screen_start` the harness
  waits up to 1 s for the voice engine's answer, which comes from another
  task.
- **Repairing the member.** If an input took the member out (kick, ban,
  leave), the next input unbans them and lets them in with a new invite,
  or with a new identity.
- **A shifted clock** (`fuzz/src/lib.rs`, `clock`). The budgets in
  `budget.rs` are token buckets on `std::time::Instant`. At fuzzing speed
  almost every input would sleep in `requests.acquire()`.
  - The server targets define `clock_gettime` themselves. Rust's std, which
    is linked statically, resolves to that definition, and it adds an
    offset to the monotonic clocks.
  - The harness raises the offset by an hour before each input, so every
    budget is full again. Nothing moves while an input runs.
  - `CLOCK_REALTIME` (dates, bans, the daily limits, libFuzzer's timeout)
    is untouched.
  - std's own timed waits would wait the offset as well. The server does
    not use them, and the harness's watchdog counts sleeps instead.
- **Catching every panic.** libFuzzer's panic hook aborts the process on a
  panic in *any* thread, even where tokio or the server's `catch_unwind`
  would have contained it. The server installs no hook of its own (checked).
  So a panic in the voice engine, which `voice.rs` contains to one
  connection, would still have been reported.
- **Not byte-for-byte reproducible.** State carries over from input to
  input: messages, bans, channels, groups, sounds, cases. A crash file still
  reproduces in practice, because one input is enough to reach most states.
  Where it did not, the trace mode shows the frames.

### Harness problems found and fixed (not server findings)

These are listed because they affected coverage and numbers in the first
runs.

1. **Truncating at a byte, not a character.** The debug string was cut in
   the middle of a character, which made the harness panic (http, after
   19 min). It is now cut at a character boundary.
2. **`HEAD` answered with a header but no body.** The first `Content-Length`
   check took this for a fault. It is correct HTTP, and `HEAD` is now
   excluded from that check.
3. **Empty scripts from random bytes.** `Vec::arbitrary` (arbitrary 1.5)
   turns most random inputs into an empty script, and with short inputs
   every enum fell back to its first variant, a random literal. Two changes
   fixed it:
   - the target now decodes ops one after another until the bytes run out;
   - every field has a first variant `Auto`, which is a valid value for
     that field (the voice channel for `voice_join`, the last message id
     for `edit`, `delete`, `react` and `eph_piece`).
4. **Download keys lapsed.** A key lapses ten minutes after its member's
   last connection closes (`FILE_KEY_GRACE`), and the clock moves an hour
   per input. The first two http runs therefore never got past
   `key_owner`, and `byte_range` was not reached. The third run takes a
   fresh key for each input and reaches it. Those first runs still covered
   everything before the key check: hash checks, path and query rejection,
   uploads, avatars, `desktop` and static files.
5. **Voice answers arrived after the harness hung up.** The voice engine
   answers from its own task, after the sentinel. Before the harness
   waited for it, joins were parsed but never completed, so nothing that
   comes after a join (renegotiation, screen share) ran.
6. **One slow unit** (11 s, session run 4). It held 11 `voice_sdp` frames
   sent while not in voice. The server rightly ignores those in silence
   (rule 5), and the harness waited 1 s for a reply to each. The harness
   now waits only after frames that are always answered. The artifact was
   dropped because it is not a server finding.

## 2. Findings

No high, medium or low findings: no remote panic, no hang, no memory blow-up,
and no invariant broken in about 1.36 billion executions.

| ID | severity | where | summary |
|---|---|---|---|
| R21-1 | info | `server/src/ws.rs:612` | Malformed-frame errors reflect serde's description, which can quote client text (up to the 300-byte cap) |
| R21-2 | info | `server/src/voice.rs:757-762`, `server/src/ws.rs` (`ScreenWatch`) | `voice_sdp` with nothing pending and `screen_watch` of nobody are answered with nothing at all |
| R21-3 | info | `proto/src/lib.rs:27-117` | The signed strings are unambiguous only under the callers' field rules; the functions do not enforce them |
| R21-4 | info | `server/src/web.rs:66-75` | `forwarded_ip` (`--trust-proxy`) was not fuzzed |

No crash, timeout or OOM inputs exist, so `fuzz/artifacts/` holds only a
README saying so. The fuzzers' crash directories are empty.

### R21-1 (info): malformed-frame errors quote what was sent

- **Where:** `server/src/ws.rs:612`,
  `Incoming::Malformed(e) => Err(Reject::bad(format!("Malformed message: {e}")))`.
- **Example input:** `{"t":"<64 hex digits>"}`.
- **What happens:** the reply is
  ``Malformed message: unknown variant `c962caee…`, expected one of `hello`, …``.
  The same happens for `invalid type: string "…"`. `Reject::new` cuts the
  text at 300 bytes, at a character boundary, and the session target
  checked this on every error (no violation).
- **Rule:** "An error quotes at most a few hundred bytes of what was sent"
  (ARCHITECTURE, Clients are not trusted, 8). It is kept.
- **Why it is listed:** this is the one place where client text comes back
  on every connection, before any handler has looked at it. An honest
  client shows these errors only in its log. A client that puts the
  message in its UI shows text that someone else chose: control
  characters, RLO and so on.
- **Suggested change (optional):** only if the team wants errors not to
  echo at all, send `Malformed message.` plus `e.classify()` and
  `e.line()`/`e.column()`.
- **Regression test:** an existing kind of test would do. Send
  `{"t":"‮<300 × 'a'>"}` and assert that the error's `message` is at
  most 303 bytes.

### R21-2 (info): some frames are answered with silence

- **Where:** `server/src/voice.rs:757-762` and `server/src/ws.rs`.
- **What happens:**
  - `Cmd::Answer` with no pending offer: "An answer to nothing is not read
    and changes nothing", and the client hears nothing back.
  - `screen_watch` of someone who shares nothing behaves the same way.
- **Rule:** this is rule 5 ("What changes nothing tells nobody") and it is
  kept.
- **Why it is listed:** it is the one family of requests for which a
  client cannot tell "ignored" from "still being worked on". Our harness
  waited on it, and so might a third-party client.
- **Suggested change:** none in the server. Document in `ARCHITECTURE.md` →
  Protocol v1 that these two frames get no reply.
- **Regression test:** not needed.

### R21-3 (info): the signed strings rely on their callers

- **Where:** `proto/src/lib.rs:27-117`.
- **What the fuzzing showed:** `proto_strings` checked that two different
  field tuples never give the same `message_payload_v2` or `act_payload`,
  as long as no field but the last holds a newline. It held.
- **The gap:** the functions themselves accept newlines anywhere. With a
  newline in `channel`, a message payload can read as one for another
  channel and id. The server is safe because every field it signs is
  validated first: `valid_id`, `is_hex`, `meta.contains('\n')`, and the
  `host` check in `admit`. Any new caller (`core/`, `native/`, a future
  frame) has to remember to do the same.
- **Rule at stake:** "Every field of every frame is checked on the server"
  (1). It holds today by discipline, not by construction.
- **Suggested change:** a `debug_assert!(!field.contains('\n'))` on every
  field except the last in each `*_payload` function. That turns a
  forgotten check into a test failure. Overflow and debug assertions are
  already on in the test builds.
- **Regression test:** a unit test in `proto/src/lib.rs` asserting that
  `message_payload("s", "a\nb", "c", 0, "")` panics in debug builds. That
  needs the assertion above to exist first.

### R21-4 (info): `forwarded_ip` was not fuzzed

- **Where:** `server/src/web.rs:66-75`.
- **The gap:** the http target's server runs without `--trust-proxy`, so
  `forwarded_ip` (which parses `X-Forwarded-For`) and the per-address limit
  in `ws_upgrade` ran 0 times. The function looks safe on reading:
  `rsplit(',').next()` and `parse` with `?`, and no indexing.
- **Suggested change:** a second fixture with `--trust-proxy` in the http
  target. Making `forwarded_ip` `pub` would allow a direct target.

## 3. Coverage

Notes on the numbers:

- Executions are summed over all runs and jobs.
- "cov" is libFuzzer's edge count at the end of the last run.
- Line coverage comes from `cargo fuzz coverage` over the final corpus,
  measured with `llvm-cov report`, for the files the target is meant to
  reach.

| target | runs × jobs × time | executions | exec/s per job | final corpus | cov (edges) |
|---|---|---|---|---|---|
| `session` | 2×19 min (first encoding) + 2×50 + 3×25 + 3×25 + 4×25 min | ≈ 1.3 M scripts (each ≈ 2 logins + up to 40 frames + 2 sentinels) | 25 – 110 | 19,156 | 24,610 |
| `http` | 19 min + 35 min + 25 min (live keys) | ≈ 2.22 M | 430 – 570 | 1,811 | 12,369 |
| `client_frame` | 25 min | 150.1 M | ≈ 100 k | 26,360 | 5,001 |
| `media` | 21 min | 1.20 G | ≈ 960 k | 183 | 177 |
| `proto_strings` | 21 min | 0.51 M | ≈ 410 (eleven ed25519 signatures per input) | 433 | 514 |
| `sdp` | 25 min | 0.93 M | ≈ 620 | 3,428 | 9,140 |

Line coverage, `session` (whole final corpus):

| file | lines hit | % |
|---|---|---|
| `server/src/ws.rs` | 2076 / 2706 | 76.7 |
| `server/src/db.rs` | 1248 / 1716 | 72.7 |
| `server/src/app.rs` | 800 / 1103 | 72.5 |
| `server/src/voice.rs` | 415 / 972 | 42.7 |
| `server/src/ephemeral.rs` | 71 / 135 | 52.6 |
| `server/src/cases.rs` | 38 / 63 | 60.3 |
| `server/src/media.rs` | 47 / 69 | 68.1 |
| `server/src/proto.rs` | 53 / 64 | 82.8 |
| `server/src/tables.rs` | 81 / 115 | 70.4 (14.8 before the last run, which switches tables on) |
| `server/src/budget.rs` | 111 / 118 | 94.1 |
| `proto/src/lib.rs` | 86 / 135 | 63.7 |

Line coverage of the other targets:

| target | file | lines hit | % |
|---|---|---|---|
| `http` (with live keys) | `server/src/web.rs` | 271 / 373 | 72.7 |
| `http` (with live keys) | `server/src/files.rs` | 183 / 226 | 81.0 |
| `media` | `server/src/media.rs` | 69 / 69 | 100 |
| `proto_strings` | `proto/src/lib.rs` | 132 / 135 | 97.8 (the 3 missed lines are the `#[cfg(test)]` module) |
| `sdp` | `str0m-0.25.0/src/sdp/parser.rs` | 596 / 670 | 89.0 |
| `sdp` | `str0m-0.25.0/src/sdp/data.rs` | 661 / 989 | 66.8 |

`client_frame` shows only 12.5% of `proto.rs` lines because the derived
`Deserialize` code is attributed to the macro, not to the file. Its edge
count is the better measure.

### Notable code not reached

- **`ws.rs`.** Every request handler was entered except these:
  - `file_changed` (`:709`);
  - `eph_go_on` (`:3095`), which needs a recipient that acknowledges;
  - `audit_shown` (`:3320`), which needs an audit log with entries hidden
    from a moderator;
  - `From<anyhow::Error> for Reject` (`:87`). No database error happened,
    which is as it should be.
- **`ephemeral.rs`: `Transfer::take` / `go_on` / `stale` never ran, even
  in the last run**, which aims `eph_piece` at the last id sent. A piece is
  only taken for a live transfer, which takes all of the following in one
  script:
  - an `eph` with valid file `meta`;
  - a correct signature;
  - a recipient who is connected and may see the channel;
  - then an `eph_piece` with that id, `file` 0, `at` 0 and base64 data.

  The fuzzer did not find that sequence. A dedicated op that sends the
  pair together would reach it. This is the clearest gap in the session
  target.
- **`tables.rs`.** Tables are off by default; the last run switches them on
  at start, and `join`, `seated`, `clear` and `table_send` are now
  reached (70%).
- **`voice.rs`.**
  - Covered: `join`, `negotiate`, `remove`, and the engine loop.
  - Not reached: `accept_answer`, everything on the UDP media path
    (`handle_datagram`, `rtp_ssrc`, `takes_stream`, `classify`, `forward`,
    `request_keyframe`, `propagate`), and `refused_anyway`.
  - The media path needs a client that completes ICE and DTLS over UDP; no
    target does that (section 4). `accept_answer` needs a pending server
    offer, which appears only when a second participant joins or a screen
    is shared, and then an answer to it within the input.
- **`files.rs` from the session side (35%).** `put` is reached only from
  the http target (81% there).
- **`web.rs`.** The not-reached parts are `forwarded_ip` and the
  `--trust-proxy` branches (R21-4), and the WebSocket upgrade itself, which
  `oneshot` cannot drive because it has no hyper upgrade. The session
  target covers it over real TCP.
- **Handshake (`handshake`, `admit`).** These are reached only with the
  harness's own valid `hello`/`auth`. Hostile `hello`/`auth` frames are
  sent only after login, where they get "Already authenticated." See
  section 4.

## 4. Targets not written, and why

1. **The pre-login handshake as its own target.** The frames would be
   hostile `hello` and `auth` (nonce, user, sig, name, host, invite,
   claim) on fresh connections. This is feasible with the same harness,
   but it was not written in the time:
   - every input needs a new TCP and WebSocket connection;
   - `admit_new_identity` and the per-address join limit have to be raised
     or reset (the clock shift resets them);
   - a valid `auth` needs the server nonce from the `challenge`, so a
     structured input has to say "sign correctly" as the session target
     does.

   `admit` and `handshake` are private. A cheaper permanent target would
   need `pub(crate)` → `pub` under `#[cfg(fuzzing)]` for `ws::admit` and an
   `Asking` constructor.
2. **Direct targets for the private validators.** These would be faster and
   deeper than going through a session:
   - in `ws.rs`: `check_meta`, `check_eph_meta`, `check_file`, `is_emoji`,
     `clean_name`, `is_invisible`, `is_deceptive`, `check_content`,
     `check_image`, `check_card`, `check_sound_file`, `check_color`,
     `check_reason`, `check_poke_text`, `valid_name`;
   - in `web.rs`: `byte_range`, `content_disposition`, `forwarded_ip`;
   - in `voice.rs`: `rtp_ssrc`, `codec_name`.

   All are private. A permanent target would need, for example, a
   `#[cfg(fuzzing)] pub mod fuzz_api` in `server/src/lib.rs` re-exporting
   them; cargo-fuzz sets `--cfg fuzzing`. The visibility was not changed
   here because production code is out of scope for this review. They are
   all reached through `session` or `http` (section 3), just slower.
3. **The voice media plane (UDP: STUN, DTLS, SRTP/RTP/RTCP).** These are
   client bytes, but beyond STUN they reach server code only after a
   completed ICE and DTLS handshake. A target would need a real WebRTC peer
   (`str0m` as client) inside the harness. Most of that parsing is
   `str0m`'s, which has its own fuzzing. The server's own code there
   (`rtp_ssrc`, `takes_stream`, `classify`, `forward`, the per-stream
   budgets) is still unfuzzed and is the largest gap left. It is contained
   by `contain()` in `voice.rs`, so a panic there costs one voice
   connection.
4. **HTTP/1 parsing, TLS and the WebSocket framing.** These are `hyper`,
   `rustls` and `tungstenite`, which are third-party and fuzzed upstream.
   The server's configuration of them was exercised:
   - the 354 kB frame limit (`MAX_FRAME_LEN`), through 256 kB strings and
     large pictures in the session target;
   - the upload piece limit (`UPLOAD_CHUNK`), through bodies in the http
     target.
5. **`--trust-proxy` and `--domain`.** These are server configurations the
   fixtures do not use: `forwarded_ip` (R21-4), and `is_own_host` with
   several domains. They would each need a second fixture.
6. **An ephemeral transfer from start to end.** This would be an op that
   sends a signed `eph` with files and then its pieces, with the right
   hashes or slightly wrong ones. It was not written in the time, and it is
   why `Transfer::take` is unreached (section 3).
7. **`core/`'s parsers of server frames.** These are out of this area
   (review 21 covers server input). The `frames.rs` generator could feed
   them with little change.
