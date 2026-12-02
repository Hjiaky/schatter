# Review 09: core connection, framing, verification

A review only: no code was changed. Every finding was checked against the
source at the cited lines. Findings R09-1 to R09-5 were also reproduced with a
throwaway test against a scripted server (helpers copied from
`core/tests/hostile.rs`, run with `cargo test -p schatter-core`, not
committed).

## 1. Scope

Files: `core/src/session.rs`, `core/src/wire.rs`, `core/src/verify.rs`,
`core/src/tls.rs`, `core/src/address.rs`, `core/src/error.rs`,
`core/src/lib.rs`, plus the signed strings in `proto/src/lib.rs` they use.
For cross-checks: `core/src/state.rs` (what a `Session` hands on),
`core/tests/hostile.rs`, `core/tests/damaged.rs`, `core/tests/session.rs`, the
server's audit entries (`server/src/ws.rs`) and how `native/` shows audit
entries. The rules come from `CLAUDE.md` ("The core trusts no server") and
`docs/ARCHITECTURE.md` → "The Rust core" and "Known gaps".

Checked: the order of the handshake; how every `Frame` variant is parsed and
bounded; which signatures are checked, against which signed string, key and
server id; the timeouts on every await a server controls; the TLS setup
against what the document says; address parsing; test coverage per frame.

## 2. Findings

| ID | Severity | Where | In short |
|----|----------|-------|----------|
| R09-1 | medium | `core/src/verify.rs:243-250` | An audit entry without `sig` is never checked: a server can write any action in a moderator's name by leaving the signature out, and the signature that `message_delete` entries carry inside `act` is not checked either |
| R09-2 | medium | `core/src/session.rs:123`, `:242`, `:858` | The event queue is bounded by count (256), not by bytes: a server can make a slow consumer hold about 256 × 140 MB |
| R09-3 | low | `core/src/session.rs:1005` (vs `:744-749`) | An `error` frame after the login is passed on whole (5 MB tested); the document says it is quoted in a few hundred bytes |
| R09-4 | low | `core/src/session.rs:898-1007` | A `server` frame that names another server id is passed on, though a `ready` that does the same is reported as forged |
| R09-5 | low | `core/src/session.rs:813` | `Timeouts { ping: 0 }` panics the session task; `next()` then returns `None` with no `Closed` event |
| R09-6 | low | `core/src/session.rs:204` | The challenge nonce may be empty or of any length up to 128 hex digits |
| R09-7 | low | `core/src/session.rs:168-174`, `:220` | The two handshake writes (`hello`, `auth`) have no timeout of their own |
| R09-8 | info | `core/src/tls.rs:139-141`, `core/Cargo.toml` | The core accepts TLS 1.2, though every Schatter server speaks only 1.3 |
| R09-9 | info | `core/src/session.rs:818-861` | While the consumer is not taking events, nothing is read or pinged, and the idle clock keeps running |
| R09-10 | info | `core/src/wire.rs:1113-1116`, `core/src/verify.rs:217` | The `reactions` list is passed on unchecked, as documented, but nothing in the repository checks it (`verify::reaction_item` has no caller) |
| R09-11 | info | `core/tests/hostile.rs` | Rules that are tested only elsewhere, or not at all, in `hostile.rs`: pinning (`ServerChanged`), `messages`, `error` and `server` after the login, unsigned audit entries |

### R09-1: unsigned audit entries pass unchecked (medium)

- **Where:** `core/src/verify.rs:243-250`. `verify::audit` returns `None`
  whenever `e.sig` is absent, whatever `act` says. Used at
  `core/src/session.rs:1000-1004`.
- **Rule broken:** "every signature that passes through is checked"
  (`CLAUDE.md`), and "a server can … not put words in anyone's mouth"
  (`docs/ARCHITECTURE.md`, Messages).
- **Background:** The server writes one kind of audit entry without a `sig`
  of its own: a moderator's `message_delete` (`server/src/ws.rs:2697-2713`).
  That entry carries the moderator's deletion signature inside `act`
  (`{"k":"message_delete","channel","id","author","ts","sig"}`), which
  `verify::deleted` could check. Every other kind is signed with
  `schatter-act-v1`.
- **Failure scenario:** A hostile server answers `audit_get` with
  `{"seq":1,"id":"…","actor":"<a moderator's id>","ts":…,"at":…,"act":"{\"k\":\"ban\",\"user\":\"<victim>\"}","sig":null}`.
  The core passes it on with `verified: None`. The native client shows
  "unsigned" in the same neutral colour as "signed"
  (`native/src/ui/dialogs.rs:1829-1833`). So a server can show any action,
  for example a ban or a role change, as a named moderator's by leaving the
  signature out, which the `Some(false)` check is meant to stop. The same
  goes for a `message_delete` entry whose embedded `sig` is forged: it is
  never looked at.
- **Known gaps?** No.
- **Suggested fix:** In `verify::audit`, when `sig` is `None`, parse `act`.
  For `k == "message_delete"`, return
  `Some(verify::deleted(server_id, channel, id, &e.actor, ts, sig))` with the
  embedded fields. For any other kind, or an `act` that does not parse,
  return `Some(false)`. Keep `None` only for a kind the protocol documents
  as unsigned, if there ever is one.
- **Suggested test (`hostile.rs`):** An `audit` frame with
  (a) `kick` in the victim's name and `sig: null`, (b) `message_delete` with a
  forged embedded `sig`, and (c) `message_delete` with a valid one. Expect
  `Some(false)`, `Some(false)` and `Some(true)`.

### R09-2: the event queue holds frames, not bytes (medium)

- **Where:** `core/src/session.rs:121-123` (`MAX_FRAME` 16 MB, `QUEUE` 256),
  `:242` (`mpsc::channel(QUEUE)` for events), `:858`.
- **Rule broken:** "nothing a server … sends may … grow without end", and
  `docs/ARCHITECTURE.md` → The Rust core, 2: "the queues between the core
  and its user are bounded". They are bounded in count only.
- **Failure scenario:** After the login, a server sends frames of about
  15 MB such as `{"t":"dm_settings","dm_open":true,"blocked":["","",…]}`.
  Every three bytes of the frame become a 24-byte `String`, so each parsed
  frame holds about 130 MB. While the program is busy (a UI frame, a disk
  write, a blocked `await`), up to 256 of them wait in the queue. Measured:
  four such frames left untaken raised the test process's RSS from 21 MB to
  578 MB, about 140 MB each. A full queue would hold about 35 GB, and a
  16 MB frame of the right shape takes a server well under a second to
  send.
- **Known gaps?** No.
- **Suggested fix:** Bound what is queued in bytes as well as in count. For
  example, count the wire length of each text frame as it is parsed, and
  while more than a few tens of MB are in the queue, stop reading (wait for
  the consumer) before parsing the next frame. Also give lists that a server
  has no reason to make long their own caps (`blocked`, `accepts`, `gone`,
  `members`, `entries`, …), or cap them in `Frame::parse` by
  deserialising with a counting visitor.
- **Suggested test (`hostile.rs`):** A server sends 64 frames of 15 MB of
  empty strings while the test takes no events. Measure RSS (or a test hook
  that counts queued bytes) and require it to stay under a stated bound.

### R09-3: `error` after the login is passed on whole (low)

- **Where:** `core/src/session.rs:1005` (`_ => {}` in `check`). Only the
  handshake shortens an `error`, at `:744-749`.
- **Rule broken:** `docs/ARCHITECTURE.md` → The Rust core, 2: "What a server
  says in an error is quoted in a few hundred bytes."
- **Failure scenario:** After the login, a server sends
  `{"t":"error","code":"<1 MB>","message":"<5 MB>"}`. Measured: it arrived
  as `Event::Frame(Frame::Error)` with a 1 000 000-byte `code` and a
  5 000 000-byte `message`. A program that shows or logs errors takes all
  of it, and `reference` is unbounded as well.
- **Known gaps?** No.
- **Suggested fix:** In `check`, put `Frame::Error` through `brief`: `code`
  at 64 bytes, `message` at 300, and `reference` dropped unless it is a
  `proto::valid_id`.
- **Suggested test (`hostile.rs`):** The handshake case "A refusal, with far
  too much to say", repeated after the login.

### R09-4: a `server` frame may name another server (low)

- **Where:** `core/src/session.rs:898-1007`. `check` has an arm for a
  `ready` that names another server (`:903-908`, reported as `Forged`), but
  none for `Frame::Server`.
- **Rule broken:** The session's own comment at `:900-902`: "a ready that
  names others would make what was signed for one pass for the other". The
  same holds for `server`.
- **Failure scenario:** After the login, a server sends
  `{"t":"server","server":{"id":"<another key>",…}}`. Measured: it is passed
  on as `Event::Frame(Frame::Server)` with the other id. `State` refuses it
  (`core/src/state.rs:187-193`), but a bot or command line on `Session`
  alone, as `lib.rs` invites, takes the new id, along with that server's
  `features` and `limits`.
- **Known gaps?** No.
- **Suggested fix:** In `check`, return
  `Event::Forged { what: "server", … }` when `server.id != server_id`.
- **Suggested test (`hostile.rs`):** Add the `server` case to
  `a_server_cannot_become_another_by_a_later_ready`.

### R09-5: a zero ping period panics the session task (low)

- **Where:** `core/src/session.rs:813`
  (`tokio::time::interval(t.ping)`), with `Timeouts` public and unchecked
  (`:53-64`).
- **Rule broken:** `lib.rs:15-17`, "Nothing … makes it panic", and the
  contract at `session.rs:253`: "After `Event::Closed`, and only then,
  `None`."
- **Failure scenario:** This comes from the caller, not the server. Measured
  with `options.timeouts.ping = Duration::ZERO`: `connect` succeeds, the
  spawned task panics at `session.rs:813`, and `next()` returns `None` with
  no `Closed` event. A zero `idle` closes at once as `Silent`. A zero
  `handshake` or `connect` fails as a timeout, which is acceptable.
- **Known gaps?** No.
- **Suggested fix:** Clamp the values in `Session::connect`, for example
  `ping.max(1 s)` and `idle.max(ping)`, or refuse them with
  `Error::Invalid`.
- **Suggested test:** A unit or `session.rs` test with zero timeouts:
  expect `Err(Error::Invalid)`, or a session that ends with `Closed`.

### R09-6: the challenge nonce may be empty (low)

- **Where:** `core/src/session.rs:204`:
  `proto::is_hex(&server_nonce, server_nonce.len()) || server_nonce.len() > 128`.
  `is_hex("", 0)` is true.
- **Rule broken:** "Check every field … (type, length, range, form)", held
  to the server as the server holds clients. The server makes 32 random
  bytes (64 hex digits).
- **Failure scenario:** A server sends `"nonce": ""`. Measured: the client
  signs and sends `auth` over `schatter-auth-v1\n{id}\n{host}\n`. The
  signature is bound to that server's id and host, so it is little use to
  anyone else. It is still a form no honest server sends, and a fixed nonce
  makes the login replayable at the same server for whoever records it on
  a `http://` connection.
- **Known gaps?** No (gap 10 and gap 17 are about relaying, not the nonce).
- **Suggested fix:** Require `proto::is_hex(&server_nonce, 64)`, as the
  server sends it.
- **Suggested test (`hostile.rs`):** In `a_handshake_that_goes_wrong_ends`,
  a correctly signed challenge with `nonce` `""` and with `"ab"`. Expect
  `Error::Protocol`, with no `auth` heard.

### R09-7: the handshake writes have no timeout of their own (low)

- **Where:** `core/src/session.rs:168-174` (`send` of `hello`) and `:220`
  (`send` of `auth`). `send` at `:774-779` awaits `ws.send` with no
  timeout. The connect timeout covers only `open`, and `next_frame` covers
  only reading.
- **Rule broken:** `docs/ARCHITECTURE.md` → The Rust core, 3: "Connecting,
  each step of the handshake and every write have a time".
- **Failure scenario:** In practice both frames are under 1 kB and fit the
  kernel's send buffer, so a server that never reads cannot make them wait.
  The guarantee rests on that, not on a timer.
- **Known gaps?** No.
- **Suggested fix:** Wrap both sends in
  `tokio::time::timeout(t.handshake, …)`, or wrap the whole handshake in
  one deadline.
- **Suggested test:** None that can fail today. A note in the test of
  silence is enough.

### R09-8: TLS 1.2 is accepted (info)

- **Where:** `core/src/tls.rs:139-141` (`with_safe_default_protocol_versions`)
  and `core/Cargo.toml` (rustls feature `tls12`). The server allows only
  1.3 (`server/src/tls.rs:49`).
- **Rule:** The module comment says "1.3 with the hybrid post-quantum key
  exchange where the server has it". Read as a floor, that is not what the
  code does.
- **Scenario:** A network attacker cannot downgrade a TLS 1.3 server to 1.2
  (rustls checks the downgrade sentinel). A non-Schatter front end (a
  reverse proxy) might still be reached over 1.2, without post-quantum key
  exchange.
- **Suggested fix:** Use `with_protocol_versions(&[&TLS13])` and drop
  `tls12`, unless reverse proxies that speak only TLS 1.2 are to be
  supported. In that case, say so in the comment.

### R09-9: a stalled consumer stalls the connection (info)

- **Where:** `core/src/session.rs:858`
  (`events.send(event).await` inside the `select!` arm).
- **Scenario:** While the queue is full, nothing is read, no ping goes out
  and no request is written. The idle deadline `heard + t.idle` keeps
  running, so after a long stall a healthy connection can end as
  `Closed::Silent`. A program that awaits `Handle::request` from the same
  task that reads events can also deadlock against a full queue once a
  server floods it (R09-2 makes that easy). This is documented in part at
  `:255-257`.
- **Suggested fix:** Reset `heard` after a blocked send, or use
  `try_send` / `reserve` and pause only the read arm. Document that requests
  and events must be served by different tasks.

### R09-10: the `reactions` list has no checker in the repository (info)

- **Where:** `core/src/wire.rs:1111-1116`, `core/src/verify.rs:217`. There
  are no callers of `verify::reaction_item` in `core/` or `native/`.
- **Scenario:** As documented, the core cannot check this list because the
  frame does not name the channel. No consumer in the repository does
  either, so a program that uses the frame gets the server's word. This is
  not a broken rule (the document says "whoever keeps the messages checks
  those"), but nothing keeps that promise yet.
- **Suggested fix:** Let the session remember the channel of the message a
  `reactions_get` asked about (from messages that passed through, bounded),
  and check the list there. Or add `channel` to the frame under a new
  feature.

### R09-11: hostile tests missing for some session rules (info)

`CLAUDE.md` asks for "each new frame or rule [to get] a test in
core/tests/hostile.rs". These have none there:

- Pinning: `ServerChanged` is tested only against the real server
  (`core/tests/session.rs:60-72`). There is no scripted server that proves
  another key than the pinned one, and nothing checks that no `auth`
  follows.
- `messages`: its signature path, `session.rs:971`, is shared with
  `history` but not exercised.
- `error` and `server` after the login (R09-3, R09-4).
- An audit entry without `sig` (R09-1).
- Frames of unknown types after the login: only the handshake caps them,
  at `HANDSHAKE_NOISE`. After the login they are skipped for ever. That is
  harmless (no growth, and they count as heard), but it is a rule without a
  test.

## 3. Frame coverage

"Bounds" means what the core itself holds the frame to, beyond the 16 MB
frame limit and serde's recursion limit of 128. `damaged.rs` lines are in
`frames()`, `core/tests/damaged.rs:40-128`.

| Frame | Bounds / checks in the core | hostile.rs test | damaged.rs line |
|-------|-----------------------------|-----------------|-----------------|
| challenge | v, id is 64 hex, proof verified, nonce is hex ≤128 (R09-6) | `a_server_has_to_prove_its_key`, `a_handshake_that_goes_wrong_ends` | 48 |
| ready | server and me ids match (handshake and later), `mend` of cards and cases | `a_handshake_that_goes_wrong_ends`, `a_server_cannot_become_another_by_a_later_ready`, `cards_and_cases_…` | 50 |
| error | shortened in the handshake only (R09-3) | handshake only | 52 |
| message | signature to `verified` | `nobody_has_words_put_in_their_mouth` | 53 |
| history | signature per message; the channel filter is in State | `nobody_has_words…`, `a_huge_page_of_history…`, `paging_back_and_forth…` | 55 |
| messages | signature per message | none (R09-11) | 57 |
| edited | none in the session (checked in State) | none | 59 |
| file_ticket | none | none | 61 |
| files | none | none | 63 |
| file_changed | none | none | 65 |
| reaction | signature, else `Forged` | `nobody_has_words…`, `reactions_on_a_message_have_an_end` | 68 |
| reactions | none (R09-10) | none | 71 |
| dm | none | none | 74 |
| dm_settings | none (list unbounded, R09-2) | none | 76 |
| poke | signature names me, one line ≤100 characters | `a_poke_is_from_whoever_signed_it…` | 78 |
| poked | none | none | 80 |
| acl | none | none | 81 |
| read, notify | none | none | 82, 83 |
| member | `mend` | `cards_and_cases_…` | 84 |
| channel, channel_deleted | none | none | 85, 86 |
| server | none: another id passes (R09-4) | none | 87 |
| invite, acted | none | `nonsense_after_the_login…` (as filler) | 88, 89 |
| members | none | none | 90 |
| deleted | signature to `verified` | `nobody_has_words…` | 92 |
| purged | none | none | 94 |
| invites, bans | none | none | 96, 99 |
| audit | signature to `verified`; unsigned not checked (R09-1) | `nobody_has_words…` (forged sig only) | 102 |
| member_info, presence | none | none | 105, 108 |
| voice_state | none | none | 110 |
| voice_answer, voice_offer, voice_closed | SDP ≤512 kB in `voice.rs` | `a_voice_connection_a_server_breaks_ends_alone` | 111, 112, 114 |
| screen_codecs | none (list unbounded) | none | 113 |
| table | only tables asked for, ≤16 users, 64-hex ids, none twice | `a_server_that_lies_about_tables…` | 115 |
| table_data | seated sender, base64 ≤4096 bytes | `a_server_that_lies_about_tables…`, `a_flood_at_a_table…`, `what_is_sent_to_a_table…` | 117 |
| eph | signature, freshness | `ephemeral_messages_are_their_authors_and_of_now` | 120 |
| eph_sent, eph_piece, eph_ack, eph_end | none in the session (pieces in `ephemeral::Incoming`) | none in hostile.rs | 122-125 |
| cases | source, gained ≤ n, shelf consistency, ≤1024 items | `cards_and_cases_…` | 126, 127 |
| case_opened | `Item::sound` | `cards_and_cases_…` | 128 |
| unknown type | skipped; capped at 8 in the handshake only | `a_handshake_that_goes_wrong_ends`, `nonsense_after_the_login…` | `damaged.rs:194` |

Every `Frame` variant has a line in `damaged.rs`. Frames with "none" carry
nothing signed and are the server's word by design. For those, the only
limit is the frame size, which R09-2 shows is not enough for queued memory.

## 4. Checked and upheld

- **Order of the handshake.** Only `hello` (a fresh 32-byte random nonce,
  `session.rs:167-174`) goes out before the proof. The proof is checked
  before anything else: a 64-hex id and `verify_strict` over
  `schatter-server-v1\n{Nc}\n{Ns}` (`:185-188`). The pin is compared after
  the proof and before `auth` (`:194-201`). `auth`, `invite` and `claim`
  follow only then. `hostile.rs` asserts that no `auth` follows a bad proof.
- **Signed strings.** Every check in `verify.rs` uses the `proto/` builder
  for its kind, with the session's proven `server_id`
  (`session.rs:848`). Each signed string starts with its own
  `schatter-…-v1/v2` prefix (`proto/src/lib.rs:19-116`), so a signature for
  one kind does not pass for another. A poke is checked with `to = me`
  (`session.rs:944`). `ready` is held to the proven server and user ids
  after the login too (`:903`).
- **What is signed is one line.** Outgoing ids, channels, meta and emoji
  are refused when they hold `\n` or `\r` (`check_line`, `check_id`).
  `auth` is signed over `host_header()`, which `Address::parse` limits to
  `[a-z0-9._-]`, a bracketed IPv6 address, and a port.
- **Timeouts.** TCP, DNS, TLS and the WebSocket upgrade come under
  `t.connect` (`:162`). Each handshake read comes under `t.handshake`, with
  at most 8 frames of noise (`:782-802`). After the login, silence ends the
  session after `t.idle` (`:821`), and every write is under `t.idle`
  (`:884-894`). Close takes at most 1 s (`:878`).
- **Size limits in the library.** tungstenite 0.30 caps the HTTP upgrade
  response at 64 kB and 512 packets (`handshake/machine.rs:169-170`).
  `max_message_size` and `max_frame_size` are 16 MB (`:765-767`), and a
  larger frame closes the session (tested). There is no permessage-deflate,
  so there is no decompression bomb. Pongs to a server's pings take a
  single slot in tungstenite. serde_json's recursion limit (128) bounds
  nesting, including the `serde_json::Value` fields `desktop` and `native`
  (tested with 5000 `[`).
- **Unreadable frames.** Frames are dropped with a reason of at most about
  200 bytes (`wire.rs:1279`), and the session ends after 64 in a row
  (`:851-853`). Binary frames are ignored.
- **No reconnect loop.** The core has none (documented), so there is
  nothing to spin.
- **TLS.** Certificates are checked against webpki roots plus the caller's
  `extra_roots`. There is no option to skip the check, which matches
  "it checks certificates as a browser does" and gap 17. SNI and the
  certificate name come from the parsed host. TLS errors are shortened to
  200 bytes.
- **Addresses.** Length ≤300. The scheme must be one of the four.
  User-info (`@`) is refused, so backslash and `@` tricks fail. A port
  must be 1-65535 digits only. IPv6 must parse and has no zone id. Host
  names are ASCII only, so there are no IDN confusables. Tested at
  `address.rs:131-153` and `damaged.rs:259`.
- **Errors.** Every message from a server or the network reaches `Error`
  through `brief` (`error.rs:101-110`, cut at a character boundary). The
  `ServerChanged` field `found` is a proven 64-hex id.
- **Pokes and ephemeral messages.** Their text is held to one line of 100
  characters with no bidi controls. Ephemeral messages are held to their
  signed `ts` and `ttl`, with saturating arithmetic
  (`ephemeral.rs:45-50`).
- **Tables and cases.** Both match the document (`session.rs:575-697`),
  with tests.

## 5. Open questions

1. Should unsigned audit entries exist at all? If `message_delete` were
   signed with `schatter-act-v1` like every other action, R09-1 would
   reduce to "no `sig` means `Some(false)`".
2. Is TLS 1.2 to a reverse proxy meant to be supported (R09-8)? If so, the
   comment in `tls.rs` and the document should say so.
3. For R09-2, which is preferred: a byte budget on the event queue, caps
   per list in `wire.rs`, or both? Per-list caps also bound the
   amplification of a single frame (about 9× from wire to heap for lists
   of short strings), which the queue budget does not.
4. A `ready`, `server` or `challenge` names `features` and `limits` that
   nothing signs. Over TLS that is fine. Over `http://` (allowed, for local
   servers) a network attacker can change them, as well as every unsigned
   frame. Should the core warn, or refuse `http://` for hosts that are not
   loopback?
