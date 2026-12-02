# Review 01: server handshake and authentication

A gap report against the rules in `CLAUDE.md` and in `docs/ARCHITECTURE.md`
("Clients are not trusted", "Abuse resistance", "Known gaps"). It is a review
only: no code was changed. Every finding below was checked in the code, and
R01-1 and R01-2 were confirmed with scratch tests that were run and then
removed.

## 1. Scope

Read in full or in the parts that concern logging in:

- `server/src/ws.rs` lines 1–600: `handle`, `enter`, `Leaving`, `write_loop`,
  `next_frame`/`next_msg`, `handshake`, `admit`, `ready_for`, `resync`, the
  start of `Conn::run` and `dispatch` (the re-check of membership on every
  request), `Action::Ban`/`remove` (ws.rs:1975–2035, 1833–1850),
  `Action::InviteCreate` (ws.rs:2067–2105), `Action::ServerUpdate`
  (`invites_by`, ws.rs:2375–2410).
- `server/src/auth.rs` (all) and `proto/src/lib.rs` (`server_proof_payload`,
  `auth_payload`, `is_hex`, `verify`).
- `server/src/web.rs:62–138` (`forwarded_ip`, `ws_upgrade`: `--trust-proxy`,
  address grouping, the per-address limits, frame size).
- `server/src/limits.rs:30–120` (`group`, `Arrivals`, `Limits::admit`).
- `server/src/app.rs:430–700` (`turn`, `budgets`, `server_info`,
  `is_blocked`, `block_addresses_of`, `admit_new_identity`, `register`,
  `unregister`, `file_key`).
- `server/src/config.rs:260–300, 395–445` (`warnings`, `public_host`,
  `is_own_host`), `server/src/lib.rs:95–125` (claim link and its age).
- `server/src/db.rs`: `user`, `admit_user`, `claim_ownership`,
  `active_ban`, `redeem_invite`, `insert_ban`, `delete_ban`, `set_user_gone`,
  `drop_dead_invites`, `delete_invite`.
- `server/src/budget.rs` (`requests`, `logins`).
- Tests: `server/tests/protocol.rs` (handshake helpers and every test about
  logins, claims, bans, invites, open servers, address limits);
  `core/tests/hostile.rs:60–230` (the core's side of the handshake).

## 2. Findings

| ID | Severity | Where | Short | Known gap? |
|----|----------|-------|-------|------------|
| R01-1 | medium | `server/src/db.rs:1826`, `server/src/ws.rs:458–466` | An invite keeps admitting people after its maker lost the right to invite (timeout, demotion, `invites_by` set to `mod`) | no |
| R01-2 | medium | `server/src/ws.rs:320–328`, `106` | Before `auth`, binary frames, pings and pongs are read without any budget: about 1 GB in 3 s on one connection | no |
| R01-3 | low | `server/src/ws.rs:428–466` | `invite` and `claim` are used (database, comparison) before their length or form is checked | no |
| R01-4 | low | `server/src/ws.rs:181–191` | The member's `logins` budget is checked only after `admit`, which already wrote to the database | no |
| R01-5 | info | `server/src/app.rs:567–580`, `server/src/ws.rs:2017–2019` | Banning an address only covers the addresses the person is connected from at that moment; banning someone offline blocks no address | partly (gap 1 understates it) |
| R01-6 | info | `server/src/web.rs:83–114` | With `--trust-proxy`, a connection without a usable X-Forwarded-For has no address: bans of an address and the per-address join limit do not apply to it | yes (gap 8, and a warning at run time) |

Gaps 10 and 17 (a login relayed between servers when the server does not
know its host; the login not bound to the TLS connection) and gap 15's claim
race with `--reset-owner` were confirmed in the code as described and are not
reported again.

### R01-1 — An invite outlives the authority of the one who made it

- **Severity:** medium.
- **Where:** `server/src/db.rs:1826–1836` (`redeem_invite` checks only uses
  and expiry); `server/src/ws.rs:458–466` (`admit` takes any invite that
  `redeem_invite` accepts). Authority is checked only when the invite is made
  (`server/src/ws.rs:2071–2074`).
- **Rule broken:** "Decide authority at every request from the database,
  never from what the client says or what held when it connected." (CLAUDE.md);
  "Authority is decided here, at every request, from what the database says
  now. Not from what the client claims, and not from what was true when it
  connected." (ARCHITECTURE.md, rule 3). Also against the stated design: "A
  timeout takes away deciding for others along with taking part".
- **Failure scenario** (confirmed with a scratch test against a real server):
  1. The owner sets `invites_by: "member"`. Mia (member) makes two invites,
     Mo (moderator) makes one.
  2. The owner sets `invites_by: "mod"`, times Mia out for ten minutes, and
     demotes Mo to member. Mia's own `invite_create` is now refused
     (`timed_out`).
  3. Three new keys connect with those three codes: all three get `ready`.
  A member who is timed out, a demoted moderator, or a member on a server
  that now says only moderators invite, keeps bringing in new identities for
  as long as their invites run (by default forever, with no use limit).
  `set_user_gone` (`db.rs:1990–1998`) ends a removed member's invites, but
  nothing does the same for these three changes. Since a ban holds one key and
  "a new key needs a new invite" (gap 1), a timed-out member who already made
  an unlimited invite has a door that a timeout was meant to close.
- **Already in Known gaps?** No. Gap 2 talks about an unlimited invite link
  "in the wild … until it is revoked", which is about invites that were
  legitimately made, not about authority that was taken away.
- **Suggested fix:** check the maker's authority when the invite is redeemed,
  inside the same turn: join `invites.created_by` to `users` in
  `redeem_invite` (or check before it) and accept the invite only if the maker
  is a member, not timed out (`muted_until` is null or in the past), and either
  `role >= mod` or the `invites_by` setting is `member`. Making the invites
  expire in the timeout, role and `server_update` actions (as `set_user_gone`
  does) would also work, but then lifting a timeout does not bring them back,
  and a check at redemption is the rule as written.
- **Suggested test** (`server/tests/protocol.rs`,
  `an_invite_admits_only_while_its_maker_may_invite`): the scenario above;
  each of the three codes must be refused with `invite_required`, the uses
  must not be counted, and after the timeout is lifted / `invites_by` goes
  back to `member` the matching invites work again (or stay dead, whichever
  the fix decides; the test should say which).

### R01-2 — Frames before `auth` have no budget

- **Severity:** medium.
- **Where:** `server/src/ws.rs:320–328` (`next_msg` skips `Incoming::Other`,
  meaning binary frames, pings and pongs, in a loop), bounded only by
  `LOGIN_TIMEOUT` (20 s, `ws.rs:25,106`). After login the same frames are
  counted (`self.budgets.requests.acquire()` at `ws.rs:594` comes before
  `Incoming::Other => continue`), but before login no budget exists.
- **Rule broken:** "Put whatever is stored, fans out or costs work on a budget
  in `server/src/budget.rs`." / "Whatever costs has a budget" (rule 4); and
  "Every member has a request budget that every frame they send counts
  against, a ping or a malformed one included" (Abuse resistance →
  Requests), which a connection that has not logged in avoids entirely.
- **Failure scenario** (confirmed with a scratch test against a real server on
  loopback): open `/ws`, send no `hello`, send 300 kB binary frames in a loop.
  The server took 1 050 000 000 bytes in 3 s on one connection and never
  refused one. Each frame is unmasked and buffered up to `MAX_FRAME_LEN`
  (354 kB) before it is thrown away. For 20 s per connection, multiplied by
  the connections allowed per address (and across addresses, gap 9), an
  unauthenticated peer makes the server spend CPU and memory bandwidth with
  no key and no invite. The same works between `hello` and `auth`.
- **Already in Known gaps?** No. Gap 9 is about holding connections, not about
  how much one connection may send before it logs in.
- **Suggested fix:** before `auth`, accept only text frames, and end the
  connection at the first non-JSON-text frame (a client has no reason to send
  anything else in the handshake), or give the handshake a small budget of
  its own: for example at most 4 frames and a few kB in all before `auth`.
  Lower the frame size limit for the handshake too: `hello` and `auth` fit in
  well under 2 kB.
- **Suggested test** (`a_connection_that_has_not_logged_in_may_send_little`):
  send binary frames, then pings, then text frames of 300 kB before `hello`
  and between `hello` and `auth`; the server must close the connection within
  a small number of frames or bytes, not after 20 s.

### R01-3 — `invite` and `claim` are used before they are checked

- **Severity:** low.
- **Where:** `server/src/ws.rs:428–438` (`claim`: compared in constant time
  against the stored token, any length); `server/src/ws.rs:458–461`
  (`invite`: handed to `redeem_invite`, which runs an `UPDATE … WHERE code = ?1`
  with it, any length or content).
- **Rule broken:** "Check every field on the server (type, length, range,
  form) before it is used, stored or passed on." (CLAUDE.md; rule 1).
- **Failure scenario** (confirmed): an `auth` with a 300 000-byte `invite` or
  `claim` gets `invite_required` or `forbidden`. Nothing breaks, because
  SQLite binds the value and the comparison is bounded by the frame, but the
  field reaches the database unchecked and costs a write transaction
  (`UPDATE` on `invites`) for every attempt. Codes from `auth::random_code`
  are always 12 characters from a fixed alphabet.
- **Already in Known gaps?** No.
- **Suggested fix:** refuse an `invite` or `claim` that is not exactly 12 of the
  `random_code` alphabet (a helper next to `random_code`, e.g.
  `auth::is_code`), with the same refusal as an invalid code, before the
  database is asked.
- **Suggested test:** `auth` with `invite`/`claim` of 13 characters, of
  upper-case letters and of 300 kB; each must be refused like an unknown code,
  and an invite's `uses` must be unchanged.

### R01-4 — The `logins` budget is checked after `admit` has written

- **Severity:** low.
- **Where:** `server/src/ws.rs:181–191`: `admit` (which can call
  `active_ban` (a `DELETE`), `redeem_invite` (an `UPDATE`), `admit_user` (an
  `INSERT … ON CONFLICT`) and `claim_ownership`) runs first; only then is
  `budgets.logins.take()` checked.
- **Rule broken:** "Put whatever is stored, fans out or costs work on a
  budget" (rule 4). The work happens whether the budget allows it or not.
- **Failure scenario:** a member whose `logins` budget (20 at once, then 1
  every 2 s, `budget.rs:173`) is used up keeps connecting; each attempt still
  verifies a signature and reads the database before being refused. For a key
  that is not a member, every attempt also runs `DELETE FROM bans …` in
  `active_ban`. A new identity whose login is refused here has already used
  an invite and been written as a member. The per-address connection rate
  (`--max-connects-per-minute`) bounds all of this, so the cost is small.
- **Already in Known gaps?** No.
- **Suggested fix:** look up the budget for `asking.user` and take a token from
  `logins` right after the signature check, before any database access
  (`app.budgets` only builds an in-memory entry, and `forget_idle_budgets`
  drops it again). If one entry per key that never became a member is
  unwanted, check for a token first and take it after `admit`.
- **Suggested test:** use up a key's `logins` budget, then log in once more
  with that key and a valid invite (after it left, so that it comes in as a
  new identity). The login must be refused as `rate_limited`, and neither the
  invite's `uses` nor the key's membership may change.

### R01-5 — An address ban covers only the connections open at that moment

- **Severity:** info.
- **Where:** `server/src/app.rs:567–580` (`block_addresses_of` reads the
  addresses of live sessions); `server/src/ws.rs:2017–2019`.
- **Rule broken:** none outright; the documentation is less exact than the
  code. Gap 1 says "a ban can also refuse the person's network address for a
  day", which a reader takes to hold for any ban. Banning someone who is
  offline blocks no address, and the moderator is not told.
- **Already in Known gaps?** Partly: gap 1 covers it in spirit but understates
  it.
- **Suggested fix:** say in gap 1 that only the addresses the person is
  connected from at that moment are refused. Optionally remember the last
  address of each member in memory (on the same footing as the block list)
  so that an offline ban can use it, or say in the `acted` reply whether an
  address was blocked.
- **Suggested test:** ban an offline member with the address option; assert
  what the documentation then says (no address refused, or the last one
  refused).

### R01-6 — With `--trust-proxy`, no header means no address

- **Severity:** info.
- **Where:** `server/src/web.rs:83–114`. `counted` falls back to the peer
  address for the connection limits, but `ip` (used for bans of an address and
  for `admit_new_identity`) is `None` when the header is missing or cannot be
  read.
- **Already in Known gaps?** Yes: gap 8, plus the warning written on the first
  such connection. Listed for completeness: on an `--open` server,
  `admit_new_identity(None)` (`app.rs:585–600`) counts such joins only against
  the total per hour, never per address.

## 3. Missing tests

Rule 9 / CLAUDE.md ask for a test in `server/tests/protocol.rs` in which a
client misbehaves, for each request and rule. In the handshake these are
missing (none found by searching the file for the cases):

1. A `hello` with a nonce that is not 64 lowercase hex digits (expect
   `bad_request` "Invalid nonce.", then close). Behaviour checked with a
   scratch test: correct.
2. `auth` before `hello`, a second `hello` instead of `auth`, or any other
   frame in its place (expect a silent close). Checked: correct.
3. `auth.host` with a newline, or longer than 255 bytes (expect
   `bad_request` "Invalid host."). Checked: correct.
4. A client that says `hello` and never sends `auth` is closed after
   `LOGIN_TIMEOUT` (20 s). Only the 10-second limit for a connection that sends
   no byte at all is tested (`a_connection_that_says_nothing_is_closed_soon`).
5. Binary frames, pings and oversized text frames before `auth` (R01-2).
6. An invite whose maker is timed out, demoted, or no longer allowed by
   `invites_by` (R01-1).
7. `invite`/`claim` of the wrong length or alphabet (R01-3).
8. A login refused as `rate_limited` by `logins` leaves no trace in the
   database (R01-4).
9. A ban of a key that was never a member, then a login with a valid invite by
   that key (expect `banned`, and the invite's `uses` unchanged). The ban list
   tests cover banning such keys, not the login afterwards.

On the core side the handshake is covered well
(`core/tests/hostile.rs:60–230`: wrong version, silence, hanging up,
nonsense of several kinds, unknown frames forever, an oversized refusal, a
proof signed by another key, a proof over another nonce). Nothing missing
found there for this area.

## 4. Checked and upheld

- The server proves its key before the client says who it is: `challenge.sig`
  is over `schatter-server-v1\n{Nc}\n{Ns}` with a fresh 32-byte `Ns`; `Nc` must be
  64 lowercase hex digits (`ws.rs:339–341`).
- The login signature is checked with `verify_strict` after `user` and `sig`
  are checked for exact length and lowercase hex (`proto/src/lib.rs:132–160`);
  `&member.id[..8]` at `ws.rs:495` is therefore safe.
- `host` is checked for newlines and length before it goes into the signed
  string (`ws.rs:394`); with `--public-url`/`--domain` only the server's own
  hosts are taken (`config.rs:417–445`), tested in
  `login_is_bound_to_the_public_host` and
  `a_login_is_taken_through_each_of_the_server_s_domains`.
- The whole handshake (hello to auth) has a time limit (20 s); a connection
  that sends no byte is closed after 10 s; after login, silence for 90 s ends
  the connection and pings every 25 s keep honest clients alive.
- Letting someone in is one turn (`ws.rs:118–121`): the ban check, the claim,
  the invite, `register` and `ready` cannot race a ban or a kick. A ban
  closes all of the person's connections in the same turn (`remove`,
  `ws.rs:1833–1850`).
- Authority after login is taken from the database at every request:
  `dispatch` re-reads the member and closes a connection whose key is no
  longer a member (`ws.rs:770–779`).
- A banned key is refused before anything that could let it in, the claim
  link included (`ws.rs:414–426`); a ban that ran out is removed when looked
  up; lifting a ban does not make the person a member again (`db.rs:2148`).
- A blocked address is refused before the signature is even checked
  (`ws.rs:391`); addresses are grouped (IPv4, IPv6 /64) the same way for
  connection limits, bans and joins (`web.rs:110`, `limits.rs:45–57`).
- Removed members' invites stop working (`db.rs:1990–1998`).
- The claim link: compared in constant time, only for a day, used up in one
  transaction so that only one owner results
  (`many_who_present_the_claim_link_at_once_leave_one_owner_and_no_member`).
- New names are cleaned and checked (`clean_name`) only for new identities;
  an existing member's `name` in `auth` is ignored, not stored.
- `--open` throttles new identities per address and in total
  (`app.rs:585–600`), tested in `open_servers_take_in_new_people_slowly`.
- Connections per member are capped at 8 (`app.rs:613`); budgets are per
  member, shared and kept across reconnects (`app.rs:453`), tested in
  `budgets_belong_to_the_member_not_to_the_connection` and
  `a_member_can_only_connect_so_often`.
- Leaving always unregisters, also during a panic, in turn with requests
  (`Leaving`, `ws.rs:222–259`).
- Errors in the handshake are short; `Reject::new` cuts any message to 300
  bytes on a character boundary; the `host` quoted back is at most 255 bytes.
- Frames are limited to `MAX_FRAME_LEN` at the WebSocket layer, and the read
  buffer is allocated only when a frame arrives (`web.rs:124–131`).
- `--trust-proxy` takes the last X-Forwarded-For entry (the one the proxy
  wrote) and counts connections without it as their peer address
  (`web.rs:62–114`).

## 5. Open questions

1. R01-1: after a timeout ends, or `invites_by` goes back to `member`, should
   the maker's old invites work again? A check at redemption gives "yes";
   expiring them at the moment of the change gives "no". Which is wanted?
2. Is it intended that `banned` and `invite_required` tell apart, to the
   holder of a key, whether that key is banned? (It seems so: the person is
   told the reason. It only matters for rule 8 if a third party could learn
   it, and only the key's holder can sign the login.)
3. `is_own_host` compares `host` with the configured host literally, port
   included: a client that signs for `chat.example.org:443` where the public
   URL is `https://chat.example.org` is refused. Fine for the clients in this
   repository; worth one sentence in the protocol section for others.
4. `register` refuses a ninth connection while the `Leaving` task of a closed
   one still waits for its turn, so a member who reconnects quickly with all
   8 connections in use can be refused for a moment. Probably acceptable;
   not measured.
