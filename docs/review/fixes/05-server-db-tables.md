# fix-05: server database costs, tables, small leaks

Branch `claude/fix-05-server-db-tables`. All changes are under `server/`;
no client, core, native or proto file was touched. New tests are in blocks
marked `// fix-05` (end of `server/tests/protocol.rs`, `server/src/db.rs`
tests, `server/src/tables.rs` tests). Each was checked to fail with its fix
reverted (or with the fix's key line mutated).

## Findings

| ID | Status | Commit | Tests |
|---|---|---|---|
| R03-1 | fixed | 9e7c4ff | `db::tests::tombstones_are_not_walked_for_the_newest_message` |
| R03-4 | fixed | 9e7c4ff | `db::tests::a_purge_goes_in_batches`, `protocol::a_large_purge_goes_in_batches` |
| R03-10 | fixed | 9e7c4ff | `db::tests::a_binary_from_before_regular_refuses_the_database` |
| R03-11 | fixed | 9e7c4ff | `db::tests::channels_are_listed_and_moved_without_the_conversations` |
| R02-4 | fixed | 174425a | `protocol::the_reactions_of_a_message_have_an_end` |
| R19-2 | fixed | d25590f | `verify_r19_2_a_timed_out_member_is_taken_off_tables` (V6's, un-ignored), `verify_r19_2_a_timed_out_member_sends_nothing_to_a_table` (V6's guard), `a_timeout_written_elsewhere_ends_the_seat_too` |
| R14-1 | fixed | d25590f | `tables::tests::an_id_is_a_name_within_its_channel`, `protocol::a_table_id_in_use_where_one_cannot_see_makes_no_difference` |
| R11-9 | left open (needs the clients; for fix-12) | — | — |
| R07-3 | fixed | 8b79bf9 | `protocol::ephemeral_counts_do_not_tell_who_blocked` |
| R07-4 | fixed | 93e1b94 | `protocol::a_file_in_a_channel_one_cannot_see_is_not_there` |
| R07-5 | fixed for unsigned probes; signed probes left open | 3a01d6c | `protocol::mentions_do_not_tell_who_may_view_a_private_channel` |
| R07-8 | fixed (coarsened) | ef47d1d | `protocol::activity_in_a_conversation_is_not_told_to_the_millisecond` |
| R07-11 | partly fixed (since_seq, table ids); rest left open | 9e7c4ff, d25590f | as R03-4, R14-1 |
| R06-8 | left open (timing; files are fix-04's) | — | — |

### R03-1: tombstones walked for the newest message — fixed

Schema migration 15 adds `messages_live ON messages (channel_id, seq) WHERE
del_ts IS NULL`. SQLite now finds `MAX(seq)` of the live messages in
`Db::channel`, `CHANNEL_COLUMNS` (every channel in `ready`), `dms_where`,
and the `history` page and `exists` probes through it. `Db::channel`'s SQL
is now a const (`CHANNEL_ONE`) so the test checks the real statement. The
test asserts the plan names `messages_live` for `channel()` and for the
channel list, and that `channel()` takes fewer than 200 SQLite VM steps
with 5000 trailing tombstones (it took tens of thousands before).

### R03-4: one ban's purge rewrites a whole history — fixed

`db::purge_messages(conn, user, by, cutoff, upto)` walks only the banned
member's own rows (new index `messages_by_author (author, seq)`), newest
first, at most `PURGE_BATCH` (1000) per transaction. The first batch is in
the ban's transaction, as before. If more is left, `ws::purge_on` goes on
in later turns, one batch per turn, each in its own transaction, each
broadcast as `purged`. The conversation check is now a per-row `NOT EXISTS`
on the channel's primary key, not a list of every conversation.

`purged.since_seq` is now the seq of the banned member's newest message
before the window (or 0), not the newest server-wide seq before it. For a
client the set removed is the same: the member's messages after
`since_seq`. It also no longer gives away the newest seq of the whole
server (part of R07-11).

Visible to other implementations: a large purge sends several `purged`
frames for one user, each with a lower `since_seq`, the last one covering
the window. Older clients apply each in turn and end up with the same
state as from one frame. Nothing new is parsed.

Left open (Known gaps wording below): batches after the first are held in
memory only. A restart in the middle ends the purge, and the moderator has
to ban again with a purge. The audit log names the purge once, with the
ban.

### R03-10: `regular` without a schema bump — fixed

The bump to schema 15 (which also carries the indexes) makes every binary
that knows only up to 14 refuse the database. That includes binaries from
before `regular` existed. The migration's comment says so. The test
migrates to the latest version and checks that `MIGRATIONS[..14]` refuses.

Note for whoever merges: if another session also adds a migration, the two
must be put one after the other (15, 16). The test only needs the latest
version to be above 14.

### R03-11: unindexed scans over channels incl. DM rows — fixed

Migration 15 adds `channels_listed ON channels (position, created_at) WHERE
kind != 'dm'`. `Db::channels` (ordering included) and `channel_count` use
it. `update_channel` now shifts only `kind != 'dm'` rows through it,
instead of every conversation row with `position >= p`. Conversations keep
position 0, which nothing reads.

### R02-4: `reactions_get` without a fixed upper bound — fixed

`Db::reactions_upto(msg, MAX_REACTIONS_LISTED)` returns the oldest 1000
reactions (`ORDER BY ts, user, emoji`), about 260 kB, and whether there are
more. `ServerMsg::Reactions` gains `more: bool`, which is left out when
false.

Visible to other implementations: a new optional field `more` on
`reactions`, present only when the list was cut. Older clients ignore it
(the core's `Frame::Reactions` does not deny unknown fields, and the web
client reads `items` only). A client that counts reactions from this answer
counts at most 1000 signed ones for a message with more. That is what
fix-12, or whoever does the clients, may want to show as "more".

Not done: listing the number in `limits` (that would be a `server` object
change, so the docs session and the clients should decide it together).

### R19-2: a timed-out member keeps their seat — fixed

- `Action::Timeout` with an end takes the member off every table, next to
  `voice_kick`, and everyone at those tables is told.
- `table_join` and `table_send` from a member who is timed out take them
  off every table before refusing with `timed_out`. This covers a timeout
  written by another process, or one that raced the action.
- `tables_reconcile` treats `muted_until` like a missing `View`.

V6's ignored test is brought over un-ignored, with one added check (Mia is
told she was taken off). V6's guard test is brought over too.
`who_may_no_longer_see_the_channel_is_taken_off_its_tables` asserted the
old rule ("Someone who is timed out may watch, not take part"). It now
asserts the documented rule: taken off and told, and able to sit down again
once the timeout is lifted.

### R14-1: table ids are one namespace — fixed

`Tables` is keyed by `(channel, id)`. Joining an id that is in use in
another channel makes another table in this one, exactly as an unused id
does. With the member at four tables, both are `full`. A member sits at no
more than one table of an id: joining `T` in a second channel while seated
at `T` elsewhere is refused `not_found`, the same as before. That is their
own seat, so it says nothing about anyone else. So `table_leave` and
`table_send`, which name only the id, still name one table, and no frame
changed.

Two existing tests asserted the old leak and were changed:
`refusals_about_tables_say_little_and_alike` (the "elsewhere" case moved to
the new test) and `what_a_table_takes_is_checked` (joining `T1` at `#voice`
now makes a table there).

Visible to other implementations: `table_join {id, channel}` for an id in
use in another channel now answers with a `table` frame for a new table,
not `not_found`. Honest clients pick 128-bit random ids, so they never
notice.

### R11-9: table ids can be reused, counters restart — left open, for the clients

A server change cannot close this. The attacker is a malicious server: it
sets `from`, chooses what to relay, and would ignore any rule against
reusing an id. Keying tables by `(channel, id)` does not change it either.
What closes it is something fresh that only the players bind:

- `client/src/lib/game/seal.ts` and `native/crates/game/src/seal.rs` sign
  `schatter-game-v1` over `{server, table, module, n, data}`
  (`schatter_proto::game_payload`). `Checker` starts every sender at
  `n = 1`.
- Proposal for fix-12: the maker of a table draws a nonce (16 random bytes,
  hex) when they write the invitation. The invitation carries it, and
  `Context` gains it, so the payload becomes `schatter-game-v2` with the
  nonce after `table`. Both clients refuse a v1 seal at a table made with a
  nonce. Re-opening an old invitation must make a new nonce, or a new table
  id, never re-use the old pair. A server needs no change for this, since
  it relays the bytes unread.
- Until then, proposed Known-gaps wording (add to gap 21): "A table id
  names a table only while someone sits at it. A game's signed messages
  name the table id and module but nothing fresh, and every player's count
  starts at 1. So a server that kept an earlier game's messages can replay
  them, under their real senders, at a later table with the same id and
  module. An honest server cannot be made to, as it sets `from` itself."

### R07-3: `eph_sent.to` counts who blocked the author — fixed

`to`, `relay` and the `relay` budget are decided on the recipients before
the blockers are taken out. Blockers still receive nothing. A transfer that
is left with nobody to send to (everyone online blocked the author) is
still opened, and ends at its first piece with `eph_end {reason:
"nobody"}`. The same thing happens when the recipients go away.
`ephemeral_messages_keep_to_blocks_and_conversations` asserted the old
count (1) and now asserts 2.

Visible to other implementations: `eph_sent.to` can count people who
blocked the author. In a channel where every online viewer blocked the
author, a message with files is answered `relay: true` and then `eph_end
nobody`, where it used to be `relay: false`. Both are frames honest clients
already handle.

Left open: the timing of `eph_end nobody` (at the first piece, every time)
still differs from recipients leaving at random. Proposed wording under gap
19: "A message with files to a channel where everyone online has blocked
the author is ended at its first piece with `nobody`. An author who sends
files there often can tell that apart from recipients who happen to leave."

### R07-4: hidden file vs missing file — fixed

`managed_file` (`file_move`, `file_delete`) refuses a file whose channel
the member may not see (or a conversation they are not in) with
`not_found("File")`, like an unknown id. `forbidden` stays for a file in a
channel they see and may not manage. `files_list` already answered alike
(`forbidden` for a channel one may not see and for one that is not there),
and is unchanged.

### R07-5: mention check before signature — fixed for unsigned probes

`send` and `edit` verify the author's signature before `check_mentions`. A
bad-signature probe now gets `bad_signature` whoever it names.

Left open: a member can sign their own probe. Then a mention of someone who
may not view the channel is refused `bad_request`. A mention of someone who
may view it is stored and pings them. Dropping such mentions silently would
change what honest clients are told, so it is the docs' call ("who may view
a private channel is the admins' business" or not). Proposed Known-gaps
wording (next to 14): "A member who may write in a channel with a list can
learn whether a given member may see it. A signed message mentioning them
is refused if they may not, and stored, pinging them, if they may."

### R07-8: `presence.active_at` moves with private activity — fixed (coarsened)

`App::presence` gives `active_at` rounded down to the minute
(`ACTIVE_AT_STEP_MS`). Counting only activity the asker may see would not
work: clients send `active` themselves on any typing or clicking, whatever
the channel. `pictures_and_who_is_connected_how` asserted a 20 ms move and
now asserts `>=`.

Visible to other implementations: `active_at` is a multiple of 60 000.
Both clients show idle time in minutes, so nothing changes for them.

Left open: within the minute, matching still works over many minutes, and
`presence_get` has no `reads` budget (budgets are fix-01's). Proposed
wording: "`presence.active_at` is told to the minute, and moves with
activity anywhere, conversations included. Over many minutes, two people
who write to each other can be matched."

### R07-11: small counters — partly fixed

- `purged.since_seq`: no longer the newest seq of the whole server (see
  R03-4). It is the seq of one of the banned member's own messages, which
  is still a server-wide seq (gap 14).
- Table ids: fixed with R14-1.
- Audit log seq gaps, channel positions, and `/api/file/{hash}` for
  soundboard sounds: left open, as the report suggests. Wording below.

### R06-8: timing tells hidden from absent for a known hash — left open

This is in `web.rs`/`files.rs` (fix-04's files), it is timing only, and
it needs the hash first. Wording below.

## Checks

- `cargo fmt --all`: clean.
- `cargo clippy --workspace --all-targets`: no warnings.
- `cargo test --workspace`: all pass. That includes 98 server unit tests
  (4 new), 119 protocol tests (9 new or brought over), and 2 rtc tests.
- `pnpm --dir client check`: passes. No client file changed.
- `pnpm --dir client test`: 14 of 15 scripts pass. `retry.check.mjs`
  prints `retry: ok` and then never exits in this container (killed after
  10 min). Nothing it loads changed here.
- `pnpm --dir client build && cargo build`: pass.
- `node e2e/smoke.mjs`: **fails**, after 35 steps, at "a channel
  restricted to a group…": it waits for `getByTestId('member-<id>')` of
  Gus. `node e2e/older.mjs` **fails** the same way after 5 steps
  (`older.mjs:169`). Both fail identically, at the same step, against a
  server built from the base commit (`origin/claude/magical-heisenberg-m3w1vq`)
  with the same client. So this is the pre-existing `member-<id>` problem
  (members of role `member` are folded under "guests" in `Members.svelte`),
  the one the review lists for `interop.sh`. It is not caused by this
  branch. The steps after it did not run, with either server.
- Native: nothing under `native/`, `core/` or `proto/` changed, so the
  native block was not run.

## Doc changes needed

`docs/ARCHITECTURE.md`:

1. **Versions** (around line 330): add after the paragraph on
   `user_version`: "A stored value that an older binary would misread (a
   new role, say) comes with a new schema version, even if no table
   changes, so that the older binary refuses the database. Version 15
   marks the role `regular`."
2. **Tables** (around line 370):
   - Replace "`id` is chosen by whoever makes the table (`valid_id`, as
     message ids). Joining a table that exists needs the channel it is
     bound to; joining from another connection of the same member moves
     the seat there." with: "`id` is chosen by whoever makes the table
     (`valid_id`, as message ids). It names a table within its channel:
     the same id in another channel is another table. A member sits at
     one table of an id at most. Joining from another connection of the
     same member moves the seat there."
   - Refusals: replace "`not_found` (a table that is not there, is bound
     to another channel or to one the member may not see, all in the same
     words)" with "`not_found` (a table that is not there, in a channel
     that is not there or one the member may not see, or an id at which
     the member already sits in another channel, all in the same words)".
3. **Limits → Tables** (around line 1237): the sentence "Every
   `table_join` and `table_send` asks … whoever cannot is taken off and
   told" now holds. Add: "A timeout takes the member off every table at
   once, as it takes them out of voice."
4. **Ephemeral messages** (around line 249): replace "how many other people
   it reached" with "how many other people may see the channel and are
   connected, including any who blocked the author (they are handed
   nothing, and the author is not told who they are)".
5. **Reactions** (around line 187, or the list of lists that have an end):
   "`reactions_get` answers with at most 1000 reactions, the oldest, and
   `more: true` when there are more."
6. **Bans** (wherever `purge` is described; gap 15): "A purge deletes in
   batches of 1000 of the member's messages, the first with the ban and
   the rest in turns of their own, each told as `purged`. `since_seq` is
   the newest of the member's own messages before the window, or 0."
7. **Presence** (the `Presence` description): "`active_at` is rounded down
   to the minute."
8. Component list (R19-23 is the docs session's): no change from here.

Known gaps:

- **Gap 14**, add: "The audit log's `seq` shows gaps where entries the
  reader may not see lie. Channel positions are server-wide, so gaps hint
  at hidden channels. `purged.since_seq` is a seq of the banned member's
  own messages. For a hash it already knows, the time `/api/file` takes
  tells whether the file is still attached in a channel the asker cannot
  see (R06-8). `/api/file/{hash}` serves soundboard sounds to anyone with
  the hash."
- **Gap 15**, add: "A purge larger than 1000 messages goes on after the
  ban in batches held in memory. A restart in the middle ends it, and the
  moderator bans again with a purge to finish."
- **Gap 19**, add the `eph_end nobody` sentence from R07-3 above.
- **Gap 21**, add the R11-9 sentence above. Remove nothing.
- **New gap (R07-5)**: the signed-mention sentence above.
- **New gap or gap 14 (R07-8)**: the `active_at` sentence above.
