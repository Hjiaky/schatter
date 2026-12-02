# Review 11: signatures and cryptography — gap report

A review only: no code was changed. Everything below was read in the tree at
`main`, and each finding was checked either by running it or by following
the code from end to end. The scratch programs used are described where they
matter. None of them is committed.

## 1. Scope

- `proto/src/lib.rs`: every signed string, `verify`, `dm_channel_id`, `is_hex`, `valid_id`.
- Server: `server/src/auth.rs` (keys, randomness, codes), `server/src/ws.rs`
  (handshake, `admit`, message, edit, react, delete, act, poke, eph, the
  validators `check_meta`, `check_eph_meta`, `check_poke_text`,
  `check_ts`, `constant_time_eq`), `server/src/ephemeral.rs` (hashing
  pieces), `server/src/db.rs` (the `audit_log` schema, `audit_entry`,
  `open_dm`), `server/src/app.rs` (`file_key`), `server/src/config.rs`
  (`is_own_host`), `server/src/tables.rs` (table ids).
- Core: `core/src/verify.rs`, `core/src/identity.rs`, `core/src/ephemeral.rs`,
  `core/src/session.rs` (handshake, `check_line`, `check_id`, verifying
  incoming frames), `core/src/state.rs` (what is done with verified frames),
  `core/src/address.rs` (`host_header`).
- Web client: `client/src/lib/identity.ts`, `client/src/lib/protocol.ts`
  (the payload builders), `client/src/lib/util.ts` (hex, randomness, ids),
  `client/src/lib/server.svelte.ts` (handshake, verifying, history, eph,
  poke, audit), `client/src/lib/game/seal.ts`.
- Native: `native/src/store.rs` (identity file), `native/src/net.rs`
  (server pin), `native/src/ui.rs` (eph), `native/crates/game/src/seal.rs`.
- Docs: `docs/ARCHITECTURE.md` (Handshake, Messages, Ephemeral messages,
  Actions, Security notes, Known gaps, Encryption). `docs/design/identity.md`
  turned out to be about visual identity (design language, themes) and has
  nothing on keys or signatures, so it is not relevant here.

Not in scope: TLS and certificates (another area), voice/DTLS, the
desktop updater (Known gap 18).

## 2. Findings

| ID | Severity | Where | In short | Known gap |
|---|---|---|---|---|
| R11-1 | medium | `client/src/lib/server.svelte.ts:1014`, `:1845-1880`, `:2726-2735` | Web client files history under the channel it asked for but checks each signature against the channel the message names, so a server can move a signed message to another channel and it still shows as verified | no |
| R11-2 | low | `client/src/lib/identity.ts:52-58`, `client/src/lib/game/seal.ts:108`, `proto/src/lib.rs:152-167` | Web (noble, cofactored, ZIP-215) and Rust (dalek `verify_strict`) disagree on which signatures are valid. A player can exploit this for game messages, which the server relays without checking | no |
| R11-3 | low | `proto/src/lib.rs:26-31`, `core/src/verify.rs:11-30`, `client/src/lib/server.svelte.ts:2726-2735` | Receivers do not check that received fields contain no newline, so a v1 message whose text starts with a line of digits can be re-split by a server: that line is dropped and becomes `ts` | no |
| R11-4 | low | `client/src/lib/server.svelte.ts:2189`, `:2214`; `native/src/ui.rs:1459`, `:1489` | An ephemeral message can be handed out again inside its freshness window after it was dismissed or ran out, and is shown for its full `ttl` again | no (near 19/20) |
| R11-5 | info | `client/src/lib/identity.ts:29-46` | Secret seed sits as hex in `localStorage`; an unreadable stored identity is silently replaced by a new one | Security notes (storage), no (replacement) |
| R11-6 | info | `core/src/session.rs:204`, `client/src/lib/server.svelte.ts:1507-1525`, `client/src/lib/util.ts:18-19` | The server nonce may be empty (core) or anything at all (web), and the web client accepts upper-case hex for keys and signatures where proto refuses it | no |
| R11-7 | info | `core/src/verify.rs:11-22`, `client/src/lib/server.svelte.ts:2727-2729`, `client/src/components/Chat.svelte:785` | Once a message is edited, nothing signed covers its original `ts`. The time shown is the server's `at`, which nothing covers either | no (documented in spirit) |
| R11-8 | info | `client/src/lib/server.svelte.ts:1124-1133`, `core/src/state.rs:361-366`, `core/src/verify.rs:88-96` | `deleted` is acted on unverified (web) or whatever `verified` says (core); a moderator deletion in the audit log is checked by web but not by core, and its `author` is unsigned in both | no (withholding is documented) |
| R11-9 | info | `server/src/tables.rs:98-117`, `client/src/lib/game/seal.ts:83-123` | Table ids are chosen by the client and can be used again; counters start over at 1, so a server can replay an earlier game's sealed messages at a new table with the same id | no (near 21) |
| R11-10 | info | `server/src/auth.rs:18-25` | `random_code` has a modulo bias and about 59.4 bits, not the 60 its comment says | no |

### R11-1 — Web client: a signed message can be moved into another channel's history (medium)

- **Where.** `client/src/lib/server.svelte.ts:1014` hands `msg.channel` and
  `msg.messages` to `onHistory`. `onHistory` (`:1845`) puts every message into
  `this.logs[channel]`, the channel of the *frame*, on all three paths: `around`
  (`:1852-1859`), `newest` (`:1865-1880`) and older pages after that. It never
  compares `m.channel` with `channel`. `toUi` (`:1684-1691`) keeps
  `m.channel` from the server. Then `signed()` (`:2726-2735`) builds the
  payload from `m.channel`, the channel the *message* names.
- **Rule broken.** ARCHITECTURE → Messages: "a compromised or malicious server
  can withhold or reorder messages but not put words in anyone's mouth".
  Putting the channel into the signed string is meant to stop exactly this
  kind of move. The core keeps to it: `core/src/state.rs:293-295` keeps only
  the messages of a page whose `m.channel` is the channel that was asked for,
  and `core/src/state.rs:587-595` tests that.
- **Scenario.** Alice writes "yes, do it" in `#mods` (channel A). A malicious
  server answers Bob's `history` for `#general` (channel B) with a page that
  holds Alice's message with `channel: A`. The signature is checked over A
  and holds, so Bob's web client shows "yes, do it" by Alice in `#general`
  marked as verified. The same works with a direct message moved into a
  channel, or one channel's message moved into another.
- **Suggested fix.** In `onHistory`, drop every message whose `m.channel !==
  channel`, before `toUi`, on every path. The other way would be to verify
  against the log's channel. Dropping is what the core does.
- **Suggested test.** A client unit test (vitest, next to the other
  `server.svelte` tests) that feeds a `history` frame for B holding a
  message correctly signed for A. It should assert that the message is not
  in `logs[B]`, or at least is not `verified: true`.

### R11-2 — Web and Rust verify signatures by different rules; a player can split a game table (low)

- **Where.** `client/src/lib/identity.ts:52-58` calls
  `ed25519.verify(sig, msg, pub)` from `@noble/curves` 2.4.0 with no options.
  For ed25519 the default is `zip215: true`
  (`node_modules/@noble/curves/ed25519.js:119`), and the check is the
  *cofactored* equation (`abstract/edwards.js:646-659`).
  `client/src/lib/game/seal.ts:108` does the same. `proto/src/lib.rs:152-167`
  uses dalek's `verify_strict`, which refuses small-order keys and `R` and
  checks the cofactorless equation. Native game seals use the latter
  (`native/crates/game/src/seal.rs:127`).
- **Shown by running it** (scratch scripts, not committed):
  - Key `0100…00` (the identity point, small order) with signature `R =
    identity, S = 0`. Web `verify` returns **true** for *any* message.
    `proto::verify` returns false.
  - An honest-looking key and a signature made with `R' = rB + T`, where `T`
    is a point of order 8 (`c7176a70…ac037a`), and `S = r + H(R'‖A‖M)·a`.
    Web `verify` returns **true** with `zip215` both true *and false*.
    `proto::verify` returns **false**.
- **Rule lost.** Every implementation has to agree byte for byte on what is
  valid. The `proto` crate doc says it exists so that "neither can drift
  from the other", and the verifier is part of that agreement.
- **Scenario.** The server never checks game seals: it relays the bytes
  (`server/src/tables.rs`, and there is no `game_payload` anywhere under
  `server/`). A player at a table with both web and native players seals
  their moves with torsion-shifted `R`. Each web player's `Checker` accepts
  and applies them. Each native player's host refuses them as
  `bad-signature` and stops the game (`seal.rs:127`). The table is split
  and nobody can tell from the signatures who is at fault. Every other
  signed frame passes `verify_strict` on the server first, so there only a
  malicious server can deliver such signatures, and then only with keys it
  holds or members it invents. That matters little, but it still shows
  "verified" in one client and "forged" in the other.
- **Also.** Web `fromHex` (`client/src/lib/util.ts:18-19`) accepts `A-F`,
  but `proto::verify` refuses any key or signature that is not lowercase.
  A server can therefore send an upper-case `sig` or `author` that the web
  client accepts and the core refuses. That is a divergence only, not a
  forgery.
- **Suggested fix.** Give the web client one verify helper and use it in
  `identity.ts` and `seal.ts`. It should require `/^[0-9a-f]{64}$/` and
  `/^[0-9a-f]{128}$/`, pass `{ zip215: false }` (canonical encodings), and
  refuse a small-order `A` or a non-torsion-free `R` or `A`
  (`Point.fromBytes(r).isTorsionFree()`). With `R` and `A` torsion-free,
  the cofactored check accepts exactly what the cofactorless one does (see
  open question 2 for mixed-order keys).
- **Suggested test.** Shared vectors, the two above plus a non-canonical `R`
  (y ≥ p): a `proto` unit test that asserts `verify` refuses each, and a
  client test that asserts the web helper refuses each. Also a test in
  `seal.ts`/`seal.rs` that each host refuses the torsion vector.

### R11-3 — Receivers do not hold received fields to the senders' rules; v1 messages can be re-split (low)

- **Where.** The comment on `message_payload` (`proto/src/lib.rs:26-27`)
  says every field but `content` "is validated to never contain" a newline.
  That is true on the server (channel ids come from the database,
  `valid_id` on ids) and for what the core *sends* (`check_line`,
  `core/src/session.rs:727-731`). It is not true for what the core and the
  web client *receive*. `core/src/wire.rs:849-874` (`Message.id`) and
  `core/src/verify.rs:11-30` check neither `id` nor `channel`, and neither
  does `client/src/lib/server.svelte.ts:2726-2735`.
- **Scenario.** Carol sends `"3\nyes"` (v1, no meta) as id `I` at `ts = T`.
  The signed bytes are `…\n{channel}\nI\nT\n3\nyes`. A malicious server
  hands it out as `id = "I\nT"`, `ts = 3`, `content = "yes"`. That is the
  same string, so both clients show "yes" from Carol as verified, and the
  "3" is gone. Any leading lines that are integers can be stripped this
  way, one after another. v2 messages, edits, reactions, pokes, actions and
  ephemeral messages cannot be re-split like this: the field after `ts` is
  JSON, `+`/`-`, a single line, or empty where a number would have to be.
  I checked each.
- **Suggested fix.** Before verifying, hold what arrives to what the server
  holds senders to: `proto::valid_id(id)`, a channel that is
  `is_hex(_, 24)` or known, and `ts` within `0..=MAX_TIME_MS`. Do this in
  `core::verify` (or in `session.rs` before it) and in the web `signed()`,
  `onEph`, `onPoke` and the reaction paths. Anything that fails is
  unverified or dropped.
- **Suggested test.** `core/tests/hostile.rs`: a server sends a `message`
  whose `id` holds a newline and whose fields re-split a genuine v1
  signature. It must not come out `verified`. Add a line in the frames of
  `core/tests/damaged.rs`, and a matching web unit test.

### R11-4 — Ephemeral messages can be shown again within their freshness window (low)

- **Where.** The web client deduplicates only against what it still holds
  (`ephFind`, `server.svelte.ts:2031-2035`, used at `:2189`), and sets
  `until: now + e.ttl * 1000` (`:2214`), counting from when the message
  *arrived* rather than from `e.ts`. The native client does the same
  (`native/src/ui.rs:1459`, `:1489`). It also stores `cut(&e.id, 64)`, so
  an id longer than 64 never matches its own copy. `core::ephemeral::fresh`
  accepts anything up to `ts + ttl + 10 min`.
- **Scenario.** An eph with `ttl` of a day is dismissed by the reader after
  a minute. A server hands it out again at hour 24 + 9 min. It passes
  `fresh`, is not held any more, and is shown for another full day. The
  promise in ARCHITECTURE ("a server cannot hand an old one out again
  later") holds only outside that window, and "forgets it when … dismissed"
  can be undone by the server.
- **Suggested fix.** Remember the ids of dismissed or expired eph until
  `ts + ttl + slack`, within the existing count limits, and set `until` to
  `min(now + ttl, ts + ttl + slack)`. Compare full ids, or refuse ids that
  are not `valid_id`.
- **Suggested test.** Web unit test: receive, dismiss, receive the same frame
  again → not shown. Core cannot test this (it keeps no state); a native
  test in `native/` if one exists for the eph list.

### R11-5 — Browser key storage (info)

- `saveIdentity` writes the 32-byte seed as hex to `localStorage`
  (`identity.ts:44-46`), where any script of the origin can read it. A
  non-extractable WebCrypto Ed25519 `CryptoKey` in IndexedDB would keep
  even a script that got past the CSP from copying it out, though it could
  still sign while the page is open. The Security notes already say the key
  is in browser storage, guarded by the CSP.
- `loadIdentity` (`:29-41`) replaces a stored identity it cannot read (a
  failed parse, a seed not in lowercase hex, `getPublicKey` throwing) with a
  fresh one and saves it over the old entry. The old key is gone for good,
  with nothing shown to the user. Keeping the unreadable entry under
  another name, and saying so, would leave the person a way back.

### R11-6 — Handshake inputs are not held to their form (info)

- The core accepts any lowercase hex server nonce of up to 128 digits,
  including the empty one (`session.rs:204`: `is_hex(n, n.len())`). The web
  client checks neither the nonce nor `msg.server.id` beyond `verify`'s
  length check (`server.svelte.ts:1507-1525`). A server that always sends
  the same nonce gets logins it could replay, but only to itself: the
  server id and host are inside the signed string. So this is not a
  vulnerability. Requiring exactly 64 hex digits, as the server makes them
  and as the server requires of the client's nonce (`ws.rs:339`), would
  keep the strings as simple as the docs say they are.

### R11-7 — After an edit, the original `ts` is unsigned (info)

- `verify::message` and the web `signed()` check only the edit once there
  is one. `m.ts` and `m.sig` of the original are then covered by nothing.
  The web client shows `at` (`Chat.svelte:785`), the server's receive time,
  which no signature covers anyway. So the visible effect is nil today. Any
  later use of `ts` as "when the author wrote it" for an edited message
  would rest on the server's word. One sentence in ARCHITECTURE → Messages
  would say so.

### R11-8 — Deletions and the audit log (info)

- Web `deleted` removes the message without checking `sig`
  (`server.svelte.ts:1124-1133`). The core computes `verified`
  (`session.rs:992-999`), but `state.rs:361-366` removes the message whatever
  it says. Because a server may withhold anything, this is consistent with
  the documented model, but a forged `deleted` and a real one look the same.
- For a moderator's deletion, the audit entry has `sig: None` and
  server-built JSON (`ws.rs:2700-2712`). The web client checks the deletion
  signature inside it (`server.svelte.ts:2917-2929`). The core's
  `verify::audit` returns `None`, meaning "unsigned" (`verify.rs:88-96`). In
  both, the `author` field of that entry is the server's word: the
  deletion string does not name the author.

### R11-9 — Game table ids can be reused (info)

- `Tables::join` makes a table under whatever id the client names
  (`tables.rs:98-117`). Once a table empties, the id is free again. The
  game payload binds server, table id, module hash, counter and data hash,
  and counters start at 1 for each `Checker` (`seal.ts:83-123`). A
  malicious server that keeps an earlier game's sealed messages can replay
  them, attributed to their real senders, to a new table with the same id
  and module. An honest server cannot be made to do this, because it sets
  `from` itself. A nonce chosen when the table is made, added to the
  `Context`, would close it.

### R11-10 — `random_code` (info)

- `ALPHABET[b % 31]` over 12 random bytes (`auth.rs:18-25`): 256 mod 31 = 8,
  so the first eight letters come up 9/256 of the time and the rest 8/256.
  The entropy is 12·log₂31 ≈ 59.4 bits, against "60 bits" in the comment.
  This is harmless for invite and claim codes, which are also rate limited
  and expire. Rejection sampling, or correcting the comment, would fix it.

## 3. Signed-string inventory

All builders live in `proto/src/lib.rs` and are mirrored in
`client/src/lib/protocol.ts:673-743`. Every prefix ends at the first `\n`
and no prefix is a prefix of another, so domain separation holds across all
purposes. Every string except the server proof begins with the server id
after its prefix.

| Purpose | proto builder | Signed by | Verified by: server / core / web / native | Separator safety | Replay protection |
|---|---|---|---|---|---|
| Server proof | `server_proof_payload` `schatter-server-v1\nNc\nNs` | server key | — / `session.rs:186` / `server.svelte.ts:1508` / via core | both hex (server checks Nc, `ws.rs:339`; core checks Ns form loosely, R11-6) | fresh client nonce, 32 random bytes |
| Login | `auth_payload` `schatter-auth-v1\nserver\nhost\nNs` | user | `ws.rs:407-410` | host: no `\n`, ≤255 (`ws.rs:392`) | fresh server nonce per connection; host bound only with `--domain`/`--public-url` (Known gaps 10, 17) |
| Message v1 | `message_payload` `…msg-v1\nserver\nchannel\nid\nts\ncontent` | author | `ws.rs:2788` / `verify.rs:11` / `server.svelte.ts:2731` / via core | server: channel from DB, `valid_id`; receivers do not check (R11-3) | id unique for good (tombstones); a server can replay old state |
| Message v2 | `message_payload_v2` (+ `meta`) | author | same | `meta` no `\n` (`check_meta`) | same |
| Edit | `edit_payload` (`meta` `""` when none) | author | `ws.rs:2567` / `verify.rs:33` / `:2728`, `:1058` | `meta` checked; `None` and `""` sign alike, and `""` is refused as meta | server: `ts` must be later than the last edit's; receivers take what the server shows (documented) |
| Reaction | `react_payload` (`+`/`-`, emoji last) | reactor | `ws.rs:2642` / `verify.rs:46` / `:1072`, `:2673` | emoji last | none on receivers; an older on/off can be shown again (documented: "older signed state") |
| Delete | `delete_payload` | author or moderator | `ws.rs:2681` / `verify.rs:84` / not checked (R11-8) | — | tombstone; the moderator's signature is copied into the audit log |
| Action | `act_payload` (`act` compact JSON, no `\n`) | actor | `ws.rs:1707` / `verify.rs:88` / `:2919` | `act` no `\n`, ≤ `MAX_META_LEN` | `audit_log.id` UNIQUE; a retry with the same id and act is acknowledged without effect; `at` stored next to `ts` |
| Ephemeral | `ephemeral_payload` (`ttl`, `meta` `""` when none) | author | `ws.rs:2922` (+ clock within `CLOCK_SLACK_MS`) / `verify.rs:101` + `fresh` / `:2196` + window | `meta` no `\n` | receivers: `ts`/`ttl` window; repeats inside it, R11-4 |
| Poke | `poke_payload` (`to` names the receiver) | sender | `ws.rs:1650` / `verify.rs:72` / `:3057` | text one line, no control characters | none in time (Known gap 20); web deduplicates ids while the page is open |
| Game | `game_payload` (sha256 of data) | player | **not by the server** / `native/crates/game/src/seal.rs:127` / `seal.ts:108` | all hex/decimal | per-sender counter from 1; table id can be reused (R11-9); verifier divergence (R11-2) |
| DM channel id (hash, not a signature) | `dm_channel_id` `schatter-dm-v1\nserver\nlow\nhigh` → 96 bits | — | recomputed by native (`ui.rs:1468`) | hex | — (open question 1) |

TS against Rust, byte for byte: a scratch program (not committed) built every
string with both `proto` and `protocol.ts` over 329 cases and compared their
SHA-256. The cases were contents `""`, ASCII, embedded and empty lines, NFD
`é` against NFC `é`, a ZWJ emoji, RLO, BOM and `\r\n`; `ts` values 0,
1, a current time and `MAX_TIME_MS`; `ttl` 86400; both reaction signs; game
`n` of 0, 1 and `u64::MAX` (as `bigint`); and auth and server proof. **All
329 are identical.** Neither side normalises Unicode, and both encode the
string as it is as UTF-8, which is what is wanted. Numbers: `MAX_TIME_MS`
(8.64e15) is below 2^53 and 1e21, so JS prints the same digits as Rust. The
one difference is in strings Rust cannot hold: a lone surrogate in a JS
string encodes to U+FFFD (`TextEncoder`), so `"a\ud800"` and `"a�"` sign
the same bytes. `serde_json` refuses lone surrogates, so the server never
passes one on. That limits this to what a malicious server sends a web
client, and the effect is a replacement character.

## 4. Checked and upheld

- **Domain separation.** Every signed string carries its own versioned
  prefix. The server key signs only the server proof (`ws.rs:353`, the
  only `key.sign` call). The user key signs only `proto` strings: the core's
  `identity.sign` calls are all of them, and the web `sign` callers are
  all `protocol.ts` builders.
- **Fields cannot be confused on the server.** Every field before the last is
  a server-made channel id, a `valid_id`, hex, a decimal number, or text
  refused with `\n` (host, `meta`, `act`, poke text with no control
  characters). The last field is the only free text. `None` and `""` for
  `meta` sign alike, but `""` is refused as meta (it is not a JSON object),
  so no two accepted frames collide.
- **Scope.** The server id is in every user-signed string, so nothing
  replays across servers. The channel is in every per-channel string. The
  receiver is in pokes. Server, table and module are in game seals.
- **Verification is strict on the server.** `verify_strict` refuses
  weak keys and non-canonical `S`. It runs before any write, broadcast or
  audit entry on every signed request: send, edit, react, delete, act, poke,
  eph, login. Keys and signatures must be lowercase hex of the exact length.
- **Login cannot be replayed.** The server nonce is fresh per connection
  (32 bytes from `getrandom`), and the client nonce is checked to be 64 hex
  digits. The host is bound when the server knows its address, and the
  comparison ignores case and handles several `--domain` names
  (`config.rs:417-437`). The core lowercases the host and drops the default
  port (`address.rs:60`, `:78-90`), and the web client uses `URL.host`,
  which does the same.
- **Repeats.** Message ids are unique for good and deletion leaves a tombstone.
  An edit must be newer than the last one. An action id is unique in
  `audit_log`, and a retry of the same action is only acknowledged again.
  The server holds an eph's `ts` to its own clock within the slack, and
  receivers check the window.
- **Pinning.** The web client pins the server id per address after the proof
  (`server.svelte.ts:1512-1520`) and ends the connection on any later frame
  naming another (`sameServer`). The core checks `expect_server`, `ready.server.id`
  and `ready.me.id`. The native client passes its pin (`net.rs:1144`).
- **Secret comparisons.** The claim token uses `constant_time_eq`
  (`ws.rs:432`, `:3728`). File keys and upload tickets are random and
  looked up in a hash map. Invite codes are looked up in SQLite. None of
  these compares secrets byte by byte in user code where it would matter.
- **Randomness.** Server: `getrandom` (`auth.rs:8-12`), which panics only if
  the OS has no RNG, at key generation or startup. Core: `getrandom`,
  returning `Error::Random` instead of panicking. Web: `crypto.getRandomValues`
  for the seed, nonces and the 80 random bits of message ids (`util.ts:25-49`).
  `Math.random` is used only for animations and retry jitter.
- **Keys at rest (native).** `identity.json` is 0600 in a 0700 directory, is
  never written over when it holds something else, and is tested
  (`store.rs:676-783`). `Identity`'s `Debug` never prints the secret.
- **Ephemeral files.** Server, core and web each hash every file against the
  SHA-256 signed in `meta` (`server/src/ephemeral.rs:128`,
  `core/src/ephemeral.rs:279`, `server.svelte.ts:2272-2277`).
- **Ephemeral encryption and forward secrecy.** There is none, and nothing
  claims any. ARCHITECTURE → Encryption ("passed on in plain text, though not
  stored") and Known gap 19 say so. No nonce, key agreement or forward
  secrecy exists to review.
- **Versioned algorithms.** Every string has `-v1`/`-v2`, and the identity
  file has `v: 1`. The user id is a bare Ed25519 key with no algorithm tag,
  so a hybrid post-quantum identity (Encryption section) will need a new id
  form as well as new prefixes. That is a design note, not a gap.
- **Duplicate JSON keys in `meta`.** `serde_json::Map` and `JSON.parse` both
  keep the last value, so server and clients read a signed `meta` alike.

## 5. Open questions

1. **DM ids are 96 bits.** `dm_channel_id` truncates SHA-256 to 24 hex
   digits (`proto/src/lib.rs:121-129`). `open_dm` does `INSERT OR IGNORE`
   into `channels` and adds both users to `dm_members` (`db.rs:1256-1272`).
   Someone with two keys of their own who finds `dm(V,K1) == dm(W,K2)` (a
   birthday search of about 2^48 key generations and hashes on each side)
   would seem to get one channel with four members. I have not shown this,
   and have not traced every query that assumes two members. Is a full
   32-byte id, or a check in `open_dm` that a channel it finds has exactly
   these two members, worth it?
2. **Mixed-order user keys.** dalek's `verify_strict` refuses small-order
   keys but accepts a key with a torsion component, and the server would let
   one log in. If the web client also refuses non-torsion-free keys (the fix
   for R11-2), such a member's every message would show as forged on the web
   and as verified in the core. Should the server refuse such keys at
   login, so all three agree?
3. Should the core and native client act on `deleted` only when `verified`?
   Or should the documented model ("a server can withhold") stay the reason
   a deletion needs no check?
