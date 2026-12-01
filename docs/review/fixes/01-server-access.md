# fix-01: server admission, budgets, HTTP

Branch `claude/fix-01-server-access`. Every server rule below has a test in
`server/tests/protocol.rs` (block `// fix-01: server admission, budgets,
HTTP`) or a unit test marked `// fix-01`. Each test was checked against the
code with its fix reverted (one mutation per fix, script in the session):
all 24 mutations fail their test. The one exception is said under R01-3.

Files changed: `server/src/{ws.rs (login, dispatch, budgets, eph), db.rs
(admission, daily counters, storage_of), web.rs, lib.rs (none in the end),
limits.rs, budget.rs, config.rs, files.rs, auth.rs, ephemeral.rs}`, plus one
method in `server/src/app.rs` (`known_budgets`, eight lines next to
`budgets`), and two small edits to existing tests (see "Existing tests
touched").

## Findings

### R01-1 — an invite outlives its maker's right — fixed

`db::redeem_invite` now takes a use only while the maker may invite: a
member (`status = 'member'`), not timed out (`muted_until` null or past), and
`mod` or above unless `invites_by` is `member` in `meta`. Decided from the
database in the same statement, at each redemption. Taking the right away
shuts the maker's invites; giving it back (the timeout ends, `invites_by`
back to `member`, the role back) opens them again — the check is at
redemption, as the rule is written (open question 1 of report 01).

Tests: `an_invite_admits_only_while_its_maker_may_invite` (protocol: timeout,
demotion and `invites_by` each refuse with `invite_required`, `uses`
unchanged; lifting brings them back), `db::tests::an_invite_lets_in_only_while_its_maker_may_invite`.

### R01-2 — no budget before `auth` — fixed

Before login a connection may send 8 frames and 16 kB in all (`hello` and
`auth` are two frames of well under 1 kB); binary frames, pings and pongs
count. Past that, or at any frame that is not JSON, the connection is
closed. Together with the 20-second `LOGIN_TIMEOUT` the connection has an
end before login in time, frames and bytes. A 300 kB frame is still read
once by the WebSocket layer (its size limit is set at the upgrade, before
we know anything); after it the connection is closed.

Test: `a_connection_that_has_not_logged_in_may_send_little` (binary frames
before `hello`, pings between `hello` and `auth`, a 300 kB `hello`: each is
closed within 3 s, where the old code waited 20 s).

### R01-3 — `invite` and `claim` used before their form is checked — fixed, test cannot tell

`auth::is_code` (12 characters of `random_code`'s alphabet). A login's
`invite` and `claim` of another form are refused like an unknown code
(`invite_required` / `forbidden`) before the database is asked; so are
`invite_revoke` codes (R03-8).

Test: `auth::tests::only_what_could_be_a_code_is_one` and
`codes_of_another_form_are_refused_like_unknown_ones`. **Gap in the test:**
the protocol test passes with the check removed too: a code of another form
found nothing in the database before either, and the only difference (no
`UPDATE` on `invites`) cannot be seen from outside. The 300 kB case is now
also cut by R01-2.

### R01-4 and R05-10 — `logins` taken after `admit` wrote — fixed

After the signature check, and before the database is asked, the server
looks for the key's budgets **without making them**
(`App::known_budgets`). If it holds them and `logins` is empty, the login is
refused `rate_limited` and nothing is read or written. A key the server
holds no budgets for has all of its logins left; it is counted after it is
let in, as before, so the budgets map does not get an entry for every key
that can sign (open question of R01-4).

Test: `a_login_over_the_budget_writes_nothing` (logins used up, the member
leaves, comes back at once with a valid invite: `rate_limited`, the
invite's `uses` and the membership unchanged).

### R03-9 — invite redemption and admission not one transaction — fixed

`Db::admit_invited` takes the use and writes the member in one transaction.
`Db::redeem_invite` is gone (the free function is private to `db.rs`).

Test: `an_invite_is_not_spent_on_nobody` (a trigger makes the insert of the
member fail: `internal`, and the invite's `uses` stays 0).

### R03-7 — the day's text charged for a refused action — fixed

`commit_dropping` counts the action's text inside the transaction of
`Db::audited` (`db::count_text` now takes a connection). A retry under the
same id, a duplicate id for another action, or a target found gone inside
the transaction rolls the charge back with everything else.

Test: `an_action_that_stores_nothing_uses_up_none_of_the_day`
(`--text-daily-kb=1`, six duplicate ids refused `bad_request`, a valid
action afterwards still passes).

### R02-7 — a reaction already there still uses up the day — fixed

The reaction is stored first and counted only if it was new; if the day has
no room, it is taken back in the same turn and refused `daily_limit`. One
already there, or refused for the emoji limit, costs nothing.

Test: `a_reaction_given_twice_counts_once`.

### R02-7 / R03-8 — ids and codes reach the database without a form check — fixed

`member_info.user`, `presence_get.user`, `unban.user` (64 hex digits),
`history.around`, `reactions_get.id` (`valid_id`), `invite_revoke.code`
(`is_code`) are refused like what is not there (`not_found`) before the
database is asked. (`members_get` already filtered by form.)

Test: `ids_of_another_form_are_not_looked_up`. It holds the database for
writing from outside: an `unban` of what is no key must answer `not_found`
without reaching `active_ban`'s `DELETE` (which would fail). The read
handlers are checked too, but a read is not blocked by the held lock, so
for those the test only says the answer is `not_found`.

### R05-1 and R06-2 — no budget for anonymous HTTP — fixed

`limits::Requests`: a token bucket per address (IPv4, or the /64 of IPv6,
as for connections), 1024 at once and 128 a second, for every request that
asks the database, the disk or a lock: `/api/avatar`, `/api/file`, `/f/`,
`/desktop/`, `/api/upload` (PUT and OPTIONS). Counted per request, so
keep-alive and pipelining do not get around it, and shared by all the
address's connections. Answers `429` with `Retry-After: 1` and
`Access-Control-Allow-Origin: *`. Not counted: the app's static files and
`/api/info` (from memory), and `/ws` (limits of its own). With
`--trust-proxy` the address is the forwarded one (the peer's if the header
is missing, as at `/ws`); behind a proxy without `--trust-proxy` there is
no address to count, as for connections, and the start warning now says
so. The map forgets full addresses every 10 s and holds at most 100 000;
past that a new address is refused until some are forgotten.

Honest use measured: `smoke.mjs` loads pictures, avatars and files through
these routes and never met a 429 (see "Checks").

Test: `an_address_asks_over_http_only_so_often` (1500 pipelined
`/api/file` on one connection: at least 1024 answered, the rest 429; a new
connection from the same address is still slowed; 50 `/api/info` are not
counted).

### R06-3 — no per-member budget for `/f/` downloads — fixed

Two new budgets in `budget.rs`, the member's like all others (shared,
kept across reconnects): `downloads` (240 at once, 20 a second) charged
per request after the key is resolved, answering 429; and `download_bytes`
(512 MB at once, then 2 MB a second) charged as each 64 kB chunk is read
from disk. Bytes are waited for, not refused (`TokenBucket::acquire_n`), so
a file larger than the bucket still arrives whole, just slowed.

Tests: `a_member_downloads_only_so_often` (400 pipelined downloads with one
key: 429s after the burst; another member's key is served),
`budget::tests::bytes_are_waited_for`.

### R06-12 — ticket lifetime fixed while the file size is not — fixed

A ticket lives `size / 64 kB/s`, at least 30 minutes and at most 6 hours
(`files::ticket_lifetime`), so `--max-upload-mb 2000` gives a slow link the
time it needs. Expiry and `put` use the ticket's own lifetime.

Test: `files::tests::a_large_file_has_time_to_arrive`.

### R05-2 and R19-22 — reads outside `reads` and the 1 MB unread check — fixed

`members_get`, `presence_get`, `member_info`, `acl_get` and `read` go
through `Conn::read()` (the `reads` budget and the 1 MB unread check).
`members_get` looks each id up once however often it is named.

Test: `reads_of_every_kind_draw_on_the_budget_for_reads` (each kind, asked
25 times after the others, is refused `rate_limited`; 50 copies of one id
give one entry). The unread check is the one `history` already had; no
separate test for it.

### R05-4 — the relay charged by declared bytes — fixed

What an ephemeral message's files cost is now what goes out: base64 in
frames of at most 192 kB plus 128 bytes of frame each
(`ephemeral::sent_cost`), paid up front for every recipient when the message
is sent, as before. Each piece then pays for its own frame (its base64
length plus 128, times its recipients) out of what was paid
(`Transfer::pay`); pieces smaller than a full one cost more than that and
take the rest from `relay`. A piece the budget cannot pay ends the transfer
(`eph_end` `stalled`) and is refused `rate_limited`. Honest clients send
full pieces and never reach the second charge. The `relay` bucket holds
640 MB at once (was 512) so that 8 MB, as it now counts, still reaches
about sixty connections at once; the rate (256 kB/s) is unchanged.

Tests: `ephemeral_files_are_paid_for_as_they_go_out` (7 MB to eight
connections: eight fit, not nine; with the old counting nine or more did),
`ephemeral::tests::what_goes_out_is_paid_for_as_it_is_sent`.

### R05-5 — 128 members can hold all 256 slots — fixed in part

1. Files are relayed only for someone else: if the only recipients are the
   sender's own other connections, `eph_sent.relay` is `false`, no slot is
   taken, and those connections get the message and at once `eph_end`
   `nobody` for its files.
2. A floor on how long a slot can be held without moving: past its first
   minute a transfer that has passed on less than 4 kB a second over its
   life is ended (`stalled`), so one byte every 29 seconds no longer holds a
   slot for 15 minutes. Honest transfers wait at most 15 s per 192 kB piece
   for slow recipients, which is above 12 kB/s.

Tests: `files_sent_only_to_oneself_hold_no_slot`,
`ephemeral::tests::a_transfer_that_trickles_ends`.

**Left open:** members who pair up (A sends to B and B to A, at 4 kB/s
each) can still hold slots. Proposed Known-gaps wording (next to gap 21):

> Files of ephemeral messages pass through 256 slots for the whole server,
> two per member. A transfer that moves less than 4 kB a second is ended,
> but 128 members who send to each other at that pace hold every slot, for
> 15 minutes at a time, at a cost of about 1 MB a minute each.

### R05-6 — a 0 that switches a protection off is not warned about — fixed

`Config::warnings` says so for `--max-connections-per-ip 0`,
`--max-connects-per-minute 0`, `--text-daily-kb 0`, `--max-bans 0` and the
new `--storage-member-mb 0`. The proxy warning now also names the HTTP
request budget per address.

Test: `config::tests::a_protection_switched_off_by_0_is_said_to_be_off`.

### R05-8 — daily counters and clock steps — fixed

`count_text` and `count_upload` keep the count while the stored day is
later than the one asked for, and store the later of the two: a clock
stepped back keeps the later day's count, and a member gets one fresh day
per day. A clock stepped forward across midnight starts the day early once;
the real midnight after it then starts nothing new.

Test: `db::tests::a_clock_set_back_starts_no_new_day`.

### R05-9 — `take_n` / `try_take` edge cases — fixed

`take_n` refuses a negative or NaN `n` (it took nothing and said yes);
`try_take` and the new `acquire_n` wait `Duration::MAX` instead of
panicking where the wait does not fit a `Duration`.

Tests: `budget::tests::nothing_less_than_nothing_is_taken`,
`a_rate_too_small_to_count_waits_for_ever`.

### R06-1 — storage quota with no member share — fixed

New setting `--storage-member-mb` (`SCHATTER_STORAGE_MEMBER_MB`): the room
one member's files may take. Default: a tenth of `--storage-quota-gb`, at
least `--max-upload-mb` (500 MB with the defaults); 0 for no share, which
is warned about. Counted from the database at each `file_begin`
(`Db::storage_of`: each blob once, of what the member uploaded and has not
attached, attached as uploader, and their thumbnails) plus their own open
tickets, under the tickets lock; so it is the member's and kept however
they connect. Refused with the existing code `quota` and the text "You have
stored as much as one member may on this server."

`storage_of` reads `files` by `uploader`, which has no index: one scan of
`files` per `file_begin` (which has its own budget). Adding an index needs
a migration, which I left out so as not to collide with fix-05's.

Tests: `a_member_fills_only_their_share_of_the_room_for_files`,
`files::tests::a_member_has_a_share_and_their_open_tickets_count_in_it`,
`config::tests::a_member_has_a_share_of_the_room_for_files`.

### R24-1 — HTTP/2 served on the public port — fixed

`limits::Guarded` (the stream every connection is read through, after TLS)
closes a connection whose first four bytes are `PRI ` — the HTTP/2 preface;
HTTP/1.1 has no method `PRI`. The builder flag `.http1_only()` is left as
it is (it does nothing after `.acceptor()`, as the report says); calling it
after `.acceptor()` would switch off upgrades and break `/ws`. `lib.rs`
needed no change.

Tests: `http2_is_not_spoken` (the preface and a SETTINGS frame get no
SETTINGS back; HTTP/1.1 and the WebSocket still work),
`limits::tests::a_connection_that_starts_as_http2_is_closed`.

## Protocol changes other implementations can see

All within what an honest client of this repository already does; listed
so other implementations know:

- Before `auth`: at most 8 frames and 16 kB in all, only text JSON counts
  for anything; otherwise the connection is closed.
- `invite` and `claim` that are not 12 characters of
  `abcdefghjkmnpqrstuvwxyz23456789` are refused like unknown ones.
- An invite works only while its maker may invite (it may stop and start
  working again).
- `members_get`, `presence_get`, `member_info`, `acl_get`, `read` can be
  refused `rate_limited` ("Slow down a little." / "Read what you were sent
  before asking for more.").
- `member_info`, `presence_get`, `history.around`, `reactions_get`,
  `unban`, `invite_revoke` with an id or code of the wrong form answer
  `not_found`.
- Ephemeral messages: files sent only to one's own other connections get
  `relay: false` and those connections `eph_end` `nobody`. A transfer under
  4 kB/s past its first minute is ended `stalled`. A piece the `relay`
  budget cannot pay ends the transfer (`stalled`) and is refused
  `rate_limited`.
- HTTP: `429` (with `Retry-After: 1`) from `/api/avatar`, `/api/file`,
  `/f/`, `/desktop/`, `/api/upload` per address, and from `/f/` per member.
  HTTP/2 prior knowledge is refused (connection closed).
- `file_begin` can be refused `quota` for the member's share.

No field was added or removed; older clients and servers are unaffected
beyond the refusals above.

## Existing tests touched

- `lists_a_member_fills_have_an_end`: the invite it revokes was inserted by
  hand as `live0`, which has no code's form; it is now `abcdefghjkmn`.
- `what_ephemeral_messages_send_out_is_paid_for`: a comment only (512 MB →
  640 MB, and what 8 MB costs going out). Its numbers still hold: seven fit,
  the eighth is refused.
- `db::tests::invites_respect_use_limits_and_expiry` uses `admit_invited`
  (the invite's maker is now a moderator, since makers are checked).

## Decisions made conservatively

- Invites of a maker who lost the right are refused, not deleted: the
  check is at redemption (the rule as written), so they work again when the
  right comes back. If invites should die with the right instead, expire
  them in the timeout/role/`server_update` actions.
- No HTTP budget per address behind a proxy without `--trust-proxy` (one
  shared bucket would let one client shut out everyone); the start warning
  says so.
- Per-member storage counts a blob for each member who has it (two members
  with the same bytes each pay for them).

## Checks

Commits: 977337c (WebSocket side: admission and budgets), db83e6c (HTTP).
Run on the final state:

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets`: no warnings.
- `cargo test --workspace`: all pass. Server: 107 unit, 124 protocol
  (109 + 15 new), 2 rtc; core 23 + 5 damaged + 16 hostile + 10 session +
  2 voice; proto 4. The first commit alone was also checked: 104 unit,
  121 protocol, 2 rtc, all pass.
- Mutations: each fix reverted on its own (24 mutations) makes its test
  fail; none survives. R01-3's form check in the login is the one without
  a mutation that a test catches (see R01-3).
- `pnpm --dir client build && cargo build`: ok.
- `node e2e/smoke.mjs`: **fails on `main` and on this branch alike**, at
  the same place: 35 steps pass, then `getByTestId('member-<gus id>')`
  times out, because since 7b21209 guests are folded away in the member
  list (the cause of the `interop.sh` `member-<id>` failure that fix-09
  repairs). With a local copy that unfolds the guests before each such
  step (not committed): **all 107 steps pass** against this branch, with
  pictures, avatars, files and downloads going through the new HTTP
  budgets and no 429.
- `node e2e/older.mjs`: the same pre-existing failure at step 6; with the
  same local unfolding **all 13 steps pass**.
- The client and `native/` were not changed, so `pnpm --dir client
  check/test` and the native block were not run.

## Doc changes needed

`docs/ARCHITECTURE.md`, "Abuse resistance":

- **Connections**, after "HTTP/1.1 only.": "A connection that starts as
  HTTP/2 is closed. Requests that ask the database, the disk or a lock
  (pictures, files, downloads, the desktop packages, upload pieces) have a
  budget per address, 1024 at once and 128 a second, however many
  connections they come over; behind a proxy without `--trust-proxy` there
  is no address to count, as for connections."
- **Requests**, last sentence becomes: "Connecting has a budget too,
  because every arrival is sent the whole server and told to everyone; it
  is counted before the database is asked, for every key the server holds
  budgets for. Before it has logged in a connection may send eight frames
  and 16 kB in all." And after "pages of history, lists, the audit log" add
  ", who is who (`members_get`), presence, member details, access lists,
  read marks".
- **Text**: "...ends at `--text-daily-kb` (5 MB unless set)." add: "Only
  what is stored is counted: an action that is refused, a reaction that
  was there already, costs nothing. A day starts afresh only once the
  clock has passed the last day counted, so a clock set back does not
  give anyone a second day."
- **Who is in charge**: after "the invites they made stop working" add:
  "An invite works only while its maker could make it again: a member, not
  timed out, and a moderator unless members may invite."
- **Ephemeral messages**: "from a budget of bytes counted once for each
  connection they go to (512 MB at once, then 256 kB a second)" becomes
  "from a budget of the bytes that go out, base64 and frame included,
  counted once for each connection they go to (640 MB at once, then 256 kB
  a second); a piece smaller than a full one pays for its own frame. Files
  go only to others: sent to one's own connections alone, no transfer is
  opened. A transfer that moves less than 4 kB a second past its first
  minute is ended."
- **Files**: add "A member has a share of the room for files
  (`--storage-member-mb`, a tenth of the quota unless set), counted from
  the database with what they are uploading. Downloads with a member's key
  have a budget of the member's: 240 at once and 20 a second, and their
  bytes 512 MB at once and 2 MB a second, which slows rather than refuses.
  An upload ticket lasts as long as the file takes at 64 kB a second, at
  least 30 minutes and at most 6 hours."
- **Start**: "(the limits per address behind a proxy, a trusted header on
  a port anyone reaches)" becomes "(the limits per address behind a proxy,
  a trusted header on a port anyone reaches, a 0 for
  `--max-connections-per-ip`, `--max-connects-per-minute`,
  `--text-daily-kb`, `--max-bans` or `--storage-member-mb`)".
- **Memory**: "One with more than 1 MB unread is given nothing more that
  it has to ask for (history, lists)" stays true and now holds for every
  read listed above.

`docs/ARCHITECTURE.md`, protocol section on ephemeral messages (around
line 250): "Files follow in pieces of at most 192 kB" — add "; smaller
pieces cost the sender more (each pays for its frame)" and to the list of
ends "and, past its first minute, when it moves less than 4 kB a second",
and "Files sent only to the sender's own other connections are not
relayed: `relay` is false and those connections are told `eph_end`
`nobody`."

Known gaps:

- Gap 5: add "Requests over HTTP that ask the database are held to a
  budget per address (1024, then 128 a second), which bounds one address
  and not many."
- Gap 12: "by asking alone it is about 1 MB a connection" is now true for
  every read (was not for `members_get` and the others, R05-2).
- New gap (next to 21), as under R05-5 above.
- Gap 15: "The quota for files can be passed by one upload when two finish
  at once" stays; add "A member's share is counted per member, so two
  members holding the same file each pay for it."

`README.md` / `--help` lists of settings: add `--storage-member-mb`
(`SCHATTER_STORAGE_MEMBER_MB`).

`docs/testing.md`: the protocol test count grows by 15 (109 → 124 on
`main` + fix-01 alone).
