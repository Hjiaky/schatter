# fix-02: requests that change nothing, unaudited server changes, ban authority

Branch `claude/fix-02-server-noop-audit`. Files changed: `server/src/ws.rs`
(the handlers), `server/src/db.rs` (their functions), `server/src/proto.rs`
(one constant), `server/tests/protocol.rs` (the `// fix-02` block at the
end, plus one line in `lists_a_member_fills_have_an_end`).

Every new test was run against the server without the fix (the `server/src`
changes stashed): all 12, and the changed `lists_a_member_fills_have_an_end`,
fail there. Two single mutants inside the multi-case tests were also checked:
dropping the `channel_update` position check, and always sending
`dm_settings` after `dm_policy`. The tests caught both.

## Findings

### Theme C: a request that changes nothing is not broadcast and not logged

R02-2, R02-3, R03-5, R03-12, R05-3, R07-7, R08-1, R08-11, R24-2, R24-4: **fixed.**
Each request now compares with what is stored before it writes. Where
nothing would change, it writes nothing, logs nothing and tells nobody. Two
patterns are used, both copied from what the server already did:

- *Unsigned frames* (the `set_card` pattern) are answered with nothing:
  - `set_name`: compared after `clean_name`, as stored.
  - `set_avatar`: the same picture, or none where there is none.
  - `set_icon`: the same picture, or none where there is none.
  - `sound_update`: the same name, colour and role.
  - `sound_slots`: was already silent; it is now also kept out of the log.
  - `block`: on when already blocked, off when not blocked.
  - `dm_policy`: the policy that holds. No policy stored counts as `everyone`.
  - `notify_set`: the level that holds, or `null` where the default holds.
- *Signed actions* (the `role` / `voice_mute` / `group_member` pattern) are
  refused with `bad_request` "Nothing to change.". They get no `acted`, no
  audit entry and no `ready`:
  - `group_update` with no field, or with the name and colour it has.
  - `acl_set` with the list that holds. The list is sorted and deduplicated
    before it is compared, and `null`, `[]` and no list are the same.
  - `channel_update` with the position the channel has, when no other
    channel shares that position. Moving onto a shared position still
    reorders, so it still counts as a change. If name and topic are
    unchanged too, the request is refused. Otherwise only the position is
    dropped from the change.
- `read`: a mark that does not move (the same `seq`, or an older one) is
  not written. It is answered with `read` to the asking connection only,
  because that client may stand further back and needs to learn where the
  mark is. It is not sent to the member's other connections. A mark that
  moves is told to every connection, as before.
- `ban` with `purge`: `purged` is broadcast only if the purge deleted at
  least one message. The ban itself is still logged, because it is a change.

Tests:
- `fix02_the_same_name_or_no_picture_again_tells_nobody`
- `fix02_the_same_picture_again_tells_nobody`
- `fix02_the_server_picture_it_has_tells_nobody`
- `fix02_a_sound_as_it_is_tells_nobody`
- `fix02_actions_that_state_what_holds_are_refused_and_not_logged`
- `fix02_settings_that_change_nothing_tell_no_other_device`
- `fix02_a_purge_that_deletes_nothing_tells_nobody`

In each of them a second observer (another member, or the member's second
connection) gets nothing, and the audit log does not grow. Each test also
checks that a real change still gets through. The tests that use `profile`
stay within its budget of 3, so a budget refusal cannot make them pass.

`lists_a_member_fills_have_an_end` expected `dm_settings` after blocking
someone who was already blocked. It now expects no frame and no error.

R24-3 (voice re-join) is not in this scope. It belongs to fix-03.

### R07-1 / R02-5: icon, sound slots and soundboard were not audited

**Fixed (audit). Left open (signature).** `set_icon`, `sound_slots`,
`sound_add`, `sound_update` and `sound_delete` now each write an audit
entry, in the same transaction as the change (`Conn::server_change` →
`commit`). They write it only when something changed. The entry is unsigned
(`sig: null`, the same as a moderator's `message_delete`), its actor is the
member who sent the frame, and it has no scope. So admins see it, and
moderators do not, just as they do not see groups or default lists. The
`act` is JSON written by the server:

- `{"k":"icon","hash":H|null}`
- `{"k":"sound_slots","member":n,"mod":n,"admin":n}`
- `{"k":"sound_add","id","name","color","role","file"}`
- `{"k":"sound_update","id","name","color","role"}`
- `{"k":"sound_delete","id"}`

None of these kinds is an `Action`, so a signed `act` cannot claim one
(`unsupported`). The sound functions became functions of a transaction
(`db::add_sound`, `db::update_sound`, `db::delete_sound`, `db::set_icon`).
`Db::set_avatar` is now for members only.

Test: `verify_r07_1_server_picture_slots_and_soundboard_are_logged`. This is
V6's test, brought over and no longer ignored. It also checks that each
entry is unsigned and names the owner as actor.

**Protocol change, visible to other implementations:** the audit log can
now hold entries of these five kinds. Older clients already handle entries
they do not know. The web client describes them as "unknown"
(`Moderation.svelte`, `describe` → `dialogs.audit.unknown`), native shows
the kind (`dialogs.rs`, `other => cut(other, 32)`), and both treat
`sig: null` as unsigned. The change is backwards compatible. The client
sessions may want to add sentences for them.

Making these changes signed actions would change the protocol for every
client (proto/, core, client, native), as the brief says. That half stays
open. Proposed Known-gaps wording, to replace the end of gap 10 (or to stand
as a gap of its own):

> The server's picture and the sound slots (owner) and the soundboard
> (admin) are changed by frames that carry no signature. Each change is
> written to the audit log under whoever sent it, but unsigned: the entry
> is the server's word, not the actor's, and a relayed session as above, or
> the server itself, can make one. Making them signed actions (`act`, with
> the file named by its hash) would end that.

### R03-6: a moderator could lift an admin's or the owner's ban

**Fixed.** A decision that was made is held to the rank of who made it.
`unban`, and `ban` of someone already banned (which replaces the ban, for
example to shorten it), are refused with `forbidden` unless the actor ranks
at or above `bans.banned_by`. A banner who is no longer a member ranks
lowest, as in `below()`. So moderators still share their own bans, and an
admin or the owner can lift anything a moderator did. This is the
conservative choice between the two options R03-6 gave: Roles already says
"acts only on someone below them".

Test: `fix02_a_moderator_does_not_lift_an_admin_s_ban`. It covers unban
and re-ban by a moderator over an admin's ban, a moderator lifting another
moderator's ban, and an admin lifting a moderator's ban.

### R03-3: `here` stored rows past the 20 that were charged

**Fixed: what is stored is charged.** `send` now counts one row for every
member the message pings, `here` included. Before, the count was capped at
`MAX_MENTIONS`. Storing a flag instead of rows (as `mention_all` does) would
need the set of who was online, which means a new table, so it would be a
schema change. Capping the rows at 20 would ping 20 arbitrary people. So a
`here` to N people online costs N × 250 bytes of the author's
`--text-daily-kb`. With the default of 5 MB and 2 000 people online, that
is about 10 such messages a day.

Test: `fix02_here_pays_for_the_rows_it_stores`. It has 24 members online
and `--text-daily-kb=6`. The old charge (21 rows) fitted, the real one
(25 rows) does not. The test checks that the answer is `daily_limit` and
that no `mentions` row was written.

### R02-8: a member could open as many empty conversations as there are members

**Fixed.** A member is part of at most `MAX_EMPTY_DMS` = 100 conversations
in which nothing was ever written (no `messages` row, tombstones included).
Opening another lets the oldest of them go: the channel row, its
`dm_members`, `read_state` and `notify_prefs` rows. Nobody loses anything.
Only the opener's connections were ever told of an empty conversation,
`ready` lists none, and its id is derived from the two members, so opening
it again restores it exactly. Refusing instead would have let anyone fill a
victim's quota by opening empty conversations with them. Rows are now
bounded per member by a constant. No schema change was needed.

Test: `fix02_empty_conversations_have_an_end`. It puts 100 empty
conversations into the database, opens one more, and checks that the
oldest went, the new one is there, and one with a message is kept.

### R02-9: an action id used for something else still used up the day's text

**Fixed.** `commit_dropping` charges `count_text` only if the id is not
taken yet. The check and the write run in the same turn. A retry (same
actor, same act) is still confirmed and costs nothing. Anything else under
a taken id is refused ("Duplicate action id."), as before, but no longer
charged.

Test: `fix02_a_taken_action_id_costs_no_text`. It uses `--text-daily-kb=1`.
Four refused reuses of an id are followed by a fresh `invite_create` that
still succeeds.

### R02-6 (`read` has no budget of its own)

**Left to fix-01.** The no-op half is fixed above. The budget half is R05-2
(`read` skips `reads`), which is in fix-01's scope (budgets). It is not
done here, so that `read` is not charged twice after the merge. If fix-01
leaves it, put `read` on `prefs` or `reads` in `ws.rs` → `ClientMsg::Read`.

## Checks

- `cargo fmt --all`: clean.
- `cargo clippy --workspace --all-targets`: no warnings.
- `cargo test --workspace`: all pass (server: 93 unit, 121 protocol, 2 rtc).
- `pnpm --dir client check`: passes.
- `pnpm --dir client test`: every script passes except
  `scripts/retry.check.mjs`. That script passed once ("retry: ok") and once
  hung for more than 10 minutes (it was then killed after 120 s). It uses
  no server, and the client is unchanged from `main`, so this is a flaky or
  slow check that predates this branch.
- `pnpm --dir client build` and `cargo build`: pass.
- `node e2e/smoke.mjs` **fails**, at `smoke.mjs:730`, waiting for
  `getByTestId('member-<id>')`. `node e2e/older.mjs` **fails** at
  `older.mjs:169` on the same test id. Both fail in the same place on
  `main` (`0c66423`) with this branch's changes absent. This is the
  `member-<id>` test id the client no longer renders (README → Next, 1;
  fix-09). Neither script reaches the steps after it, so the e2e runs say
  nothing about this branch either way.
- The native block was not run: nothing under `native/`, `core/` or
  `proto/` changed.

## Doc changes needed

1. **`docs/ARCHITECTURE.md` → "Clients are not trusted", rule 5** ("What
   changes nothing tells nobody"). Add:
   > This holds for the member's own other connections too: a setting, a
   > block or a policy that stands already is not written and not echoed. A
   > read mark that does not move is answered to the asking connection
   > only, with where it stands. A signed action that states what holds is
   > refused with "Nothing to change.".
2. **`docs/ARCHITECTURE.md` → Actions** ("There is no other way to change the
   server."). Replace that sentence with:
   > There is one other way to change the server: the server's picture and
   > the sound slots (owner) and the soundboard (admin) are still set by
   > frames without a signature (`set_icon`, `sound_slots`, `sound_add`,
   > `sound_update`, `sound_delete`). The server writes each change to the
   > audit log as its own, unsigned entry (`sig: null`) under who sent it,
   > with the kinds `icon`, `sound_slots`, `sound_add`, `sound_update` and
   > `sound_delete`. See Known gaps 10.
3. **Known gaps 10**: the wording under R07-1 above.
4. **`docs/ARCHITECTURE.md` → Roles**, after the moderator bullet:
   > A ban is lifted or replaced only by someone at or above the rank of
   > who made it. Moderators share their bans; one made by someone who is
   > no longer a member, any moderator may lift.
5. **`docs/ARCHITECTURE.md` → Abuse resistance → Text** ("each person it
   pings (at most twenty of them)"). Change to:
   > each person it pings (at most twenty by name; `here` one for everyone
   > online it reaches, all of them counted)
6. **`docs/ARCHITECTURE.md` → Abuse resistance → Sizes and ranges**. Add:
   > A member is part of at most 100 conversations in which nothing was
   > ever written; opening one more lets the oldest of them go.
7. **Protocol description of the frames** (wherever `read`, `notify_set`,
   `block`, `dm_policy`, `set_name`, `set_avatar`, `set_icon` and
   `sound_update` are described): each answers only when something changed.
   `read` answers the asking connection alone when the mark did not move.
   The audit log entry kinds gain the five server kinds above.
8. **`docs/testing.md`**: protocol tests go from 109 to 121 (12 new in the
   `fix-02` block; `verify_r07_1_…` comes from V6, no longer ignored).
9. **`docs/review/README.md`**: theme C and rows 15 / R03-6 / R03-3 / R02-8 /
   R02-9 are fixed on this branch. R24-3 is not; it is fix-03's.

Suggested, not done (client scope): the web ACL editor (`ChannelSettings.svelte`,
`save`) can send a list that is unchanged. The server now refuses that with
"Nothing to change.", as it already did for `role` and `voice_mute`. The
client could skip sending when nothing changed.
