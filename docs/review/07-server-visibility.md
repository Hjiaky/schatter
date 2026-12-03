# Review 07: server roles and visibility, gap report

Reviewed at `main` @ `bef43a4`. This is a review only: no code was changed.
The scratch tests mentioned below were run locally in `server/tests/protocol.rs`
and then removed. None of them is committed.

## 1. Scope

This review covers authorization and information leakage across the server
(`server/src/app.rs`, `server/src/ws.rs`, `server/src/db.rs`,
`server/src/web.rs`, `server/src/tables.rs`). It traces every path by which
data leaves the server and checks, for each path, that the recipient may see
the data according to the database at the moment it is sent. The rules it
checks against:

- `docs/ARCHITECTURE.md` → "Who may see what", "Roles", "Clients are not
  trusted" (rules 3, 5, 7, 8).
- The "Known gaps" list, in particular 6, 10, 12, 14 and 15.

The paths covered:

- `ready` and resync
- channel fan-out (`broadcast_channel`, `broadcast`, `send_to_user`)
- history, `messages_get`, reactions, read marks, presence
- voice rosters and screen watchers
- the audit log, member info, bans and invites
- ephemeral messages and their pieces, tables
- file download, avatar and sound files
- error codes, counts and sequence numbers

The server has no search request and no typing or presence broadcast (there
is no such frame in `proto.rs`), so those paths do not exist.

## 2. Findings

| ID | Sev. | Where | In short | Known gap? |
|----|------|-------|----------|-----------|
| R07-1 | medium | `ws.rs:1026-1125` | The server icon, the sound slots and the soundboard change without a signature and without an audit entry | partly 10 |
| R07-2 | low | `app.rs:1096-1162` | Moving to another voice channel leaves a stale roster for viewers of the old channel | no |
| R07-3 | low | `ws.rs:2925-2945`, `2981` | `eph_sent.to` tells the author how many online viewers blocked them | no |
| R07-4 | low | `ws.rs:678-686` | `file_move`/`file_delete`: a file id in a hidden channel gets `forbidden`, an unknown id gets `not_found` | no |
| R07-5 | low | `ws.rs:2602-2616`, `2775` vs `2788` | The mention check runs before the signature check and shows who may view a restricted channel | no |
| R07-6 | low | `ws.rs:2042-2050` | A moderator can `voice_mute` someone in a voice channel the moderator cannot see; `voice_kick` refuses this | no |
| R07-7 | low | `ws.rs:2202-2271`, `2187`, `929-939`, `1355-1363`, `2020` | Requests that change nothing are still logged and broadcast (some cause a resync of everyone) | no (amplifies 12) |
| R07-8 | info | `ws.rs:600-607`, `911-928` | `presence.active_at` moves with activity in private channels and conversations, and anyone can poll it | no |
| R07-9 | info | `ws.rs:1862-1884` | A member who leaves stays in voice until their connection is torn down | no |
| R07-10 | info | `proto.rs:156`, `ws.rs:1888-1895`, `cases.rs:6-7` | The `regular` role lets moderators widen access to channels; it is not in the "Roles" doc, and the "Cases" doc disagrees with the code | no |
| R07-11 | info | several | Small counters and ids that leak a little: audit seq gaps, `purged.since_seq`, table ids, channel positions, `/api/file` | partly 14 |

### R07-1: The server icon, sound slots and soundboard change without a signature or an audit entry

- **Severity:** medium
- **Where:**
  - `server/src/ws.rs:1113-1126` (`SetIcon`, owner)
  - `ws.rs:1083-1111` (`SoundSlots`, owner)
  - `ws.rs:1026-1081` (`SoundAdd`/`SoundUpdate`/`SoundDelete`, admin)
- **Rule broken:** "Whatever changes the server itself … is stated the same
  way: an `act` frame … The server checks the signature and the actor's
  authority and writes the action to an audit log in the same transaction as
  its effect … There is no other way to change the server" (Actions). Gap 10
  says a relayed login "cannot write, react, delete or change the server in
  their name, which all take the key".
- **What happens:** All five are plain frames. None of them calls
  `commit`/`audited`, so they carry no signature and leave no audit entry.
  `SetIcon` broadcasts a `server` frame to everyone. The other four each
  trigger `resync(app, None)`, which sends a full `ready` to every online
  member.
- **Failure scenario:** A server without `--public-url` relays the owner's
  login (gap 10). It can then replace the server picture that every member
  sees, and set the sound slots to 0. Neither change appears in the audit log,
  which "can therefore be verified by every admin". An admin can wipe or
  replace the soundboard the same way, also unlogged. Moderators reading the
  log cannot tell who did it.
- **Known gaps?** Partly. Gap 10 lists "for an admin the soundboard" among
  the unsigned frames, but not the owner's server picture or the sound slots.
  The audit side (these changes are never logged at all) is not listed
  anywhere.
- **Suggested fix:** Make `icon`, `sound_slots` and `sound_add` /
  `sound_update` / `sound_delete` signed `Action`s that go through `commit`.
  For the sound file and the picture, sign the content hash and send the
  bytes in a separate frame. Keep refusing the old frames with `unsupported`
  once clients have moved. Until then, list both frames in gap 10.
- **Suggested test:** `the_server_picture_and_soundboard_are_signed_and_logged`.
  An owner's unsigned `set_icon` is refused with `unsupported`. A signed
  `icon` action shows up in `audit_get`. An admin's sound change shows up in
  the audit log.

### R07-2: Moving to another voice channel leaves a stale roster for viewers of the old one

- **Severity:** low
- **Where:**
  - `server/src/app.rs:1096-1110`: `voice_join` replaces the presence.
  - `app.rs:1137-1162`: only the new channel's audience is told.
- **Rule broken:** "Do not pass on what would mislead or break an honest
  client" (rule 7), and "frames that belong to a channel go only to sessions
  whose user may view it".
- **What happens:** When someone already in voice joins another voice
  channel, `voice_join` sends `voice_state{channel: new}` only to those who
  may view the new channel. Viewers of the old channel who cannot see the new
  one get no `channel: None`. They keep showing the person in the old channel
  until their next `ready`, which may be hours away. Viewers who can see both
  channels are fine.
- **Failure scenario:** Mia is in the public lounge. She joins the private
  `back` channel, whose list is `u:{mia}`. Max, who sees only the lounge,
  keeps seeing Mia in the lounge. Max's client also counts her for "who is
  here", for cases display and so on. Confirmed with a scratch test: Max
  receives no `voice_state` at all.
- **Known gaps?** No.
- **Suggested fix:** In `voice_join`, when `previous` is in a different
  channel, broadcast a leave (`channel: None`) to
  `audience(old) \ audience(new)`. Or simpler: send the leave to the old
  channel's audience and the join to the new one's. Clients already handle
  that order.
- **Suggested test:** `moving_between_voice_channels_tells_the_old_channel`.
  Mia moves from the lounge into a channel Max cannot see, and Max gets
  `voice_state{user: mia, channel: null}`.

### R07-3: `eph_sent.to` tells the author how many online viewers blocked them

- **Severity:** low
- **Where:**
  - `server/src/ws.rs:2925-2945`: recipients minus blockers, counted into
    `people`.
  - `ws.rs:2981`: the count goes into `eph_sent`.
- **Rule broken:** A block is "the blocker's own business" (`ws.rs:743`,
  `:1666`). In a channel, a message from a blocked author is stored and
  broadcast with no hint to the author. "Refusals say little" (rule 8).
- **What happens:** The sender gets the number of other people who were
  handed the ephemeral message, with blockers left out. The member list
  carries the `online` flag for everyone. In a public channel, "online
  members − 1 − `to`" is therefore the number of online people who blocked
  the sender. Sending once before and once after a given person comes online
  identifies that person. The existing test already shows the leak:
  `protocol.rs:7449-7451` (`to` is 1 with two others online, one of whom
  blocked the author).
- **Failure scenario:** A harasser sends ephemeral messages each time a
  person's status flips to online, and so learns that the person blocked
  them. They have learned this without the person ever opening a
  conversation.
- **Known gaps?** No. Gap 19 discusses what `to` counts, not blocks.
- **Suggested fix:** Count blockers in `to` (the number of sessions the
  message would have reached without blocks), or report only whether the
  message reached at least one person. Conversations can keep their explicit
  `blocked` refusal, as messages already do.
- **Suggested test:** `ephemeral_counts_do_not_tell_who_blocked`. Mia blocks
  the owner, and `eph_sent.to` is the same as with no block.

### R07-4: `file_move`/`file_delete` tell a file in a hidden channel from one that does not exist

- **Severity:** low
- **Where:** `server/src/ws.rs:678-686` (`managed_file`): `db.file(id)` gives
  `not_found("File")`, then `files_channel` gives `forbidden` (`ws.rs:665-672`).
- **Rule broken:** "Refusals say little … what someone may not see is refused
  in the same words as what does not exist" (rule 8; CLAUDE.md: "refuse what
  someone may not see like what is not there").
- **What happens:** A member sends a signed `file_delete` (or `file_move`)
  for any file id. An id that exists in a channel they cannot see is refused
  with `forbidden`. An unknown id is refused with `not_found`. Confirmed with
  a scratch test: the owner uploads to a channel whose list is `r:admin`, and
  a member's `file_delete` of that id gets `forbidden`, while an id of 32
  `f`s gets `not_found`.
- **Failure scenario:** A member kept file ids from before they lost access
  (for example from `message.files[].id`), or found them in a client log. The
  member can tell whether those files are still kept in the private channel.
  This is the same kind of leak as gap 14's message-id case, but for files.
  It costs only the `actions` budget and nothing is logged.
- **Known gaps?** No. Gap 14 covers message ids only.
- **Suggested fix:** Return `not_found("File")` when `files_channel` fails
  and the member may not view the channel. Keep `forbidden` only for a
  channel they can view but not manage.
- **Suggested test:** `a_file_in_a_channel_one_cannot_see_is_not_there`. The
  two refusal codes above are equal.

### R07-5: The mention check runs before the signature and shows who may view a restricted channel

- **Severity:** low
- **Where:** `server/src/ws.rs:2775` (`check_mentions`) runs before
  `ws.rs:2788` (`auth::verify`). `check_mentions` (`ws.rs:2610-2615`) refuses
  with "You can only mention members of this channel" for anyone who may not
  view the channel.
- **Rule broken:** "Check every field … before it is used" holds, but the
  order makes this a free oracle. Access lists are readable by admins only
  (`acl_get`, `ws.rs:1302-1310`). The doc treats who may view a private
  channel as the admins' business. A refusal should not answer what the
  member could not ask directly (rule 8).
- **What happens:** A member who may send in a restricted channel sends
  `send` frames with `meta.at = [x]` and a garbage signature. The answer is
  `bad_signature` if `x` may view the channel, and `bad_request` if not.
  Nothing is stored, no valid signature is needed, and each probe costs one
  `messages` token. Confirmed with a scratch test (Max on the list:
  `bad_signature`; Zoe not on it: `bad_request`). With a valid signature the
  same oracle exists, but it costs a stored message.
- **Failure scenario:** Mia is on the list of `#club`. She works out the
  whole membership of `#club` (and from it, which groups or roles the list
  names) without being an admin.
- **Known gaps?** No.
- **Suggested fix:** Decide whether the audience of a restricted channel is
  secret from the members who see it.
  - If it is: verify the signature before `check_mentions` (and in
    `edit_message`, `ws.rs:2559` vs `2567`). Then either drop mentions of
    non-viewers silently, or refuse them in words that do not depend on the
    target.
  - If it is not: say so in "Who may see what".
- **Suggested test:** `mentions_do_not_tell_who_may_view_a_private_channel`.
  An unsigned probe gets `bad_signature` whoever is named.

### R07-6: A moderator can mute someone in a voice channel they cannot see

- **Severity:** low
- **Where:** `server/src/ws.rs:2042-2050` (`VoiceMute`: only `member_below`)
  vs `ws.rs:2052-2063` (`VoiceKick`: also requires
  `allowed(me, View, channel)`).
- **Rule broken:** "A moderator cannot disconnect someone from a voice
  channel they cannot see, and is told the same as if that person were in
  none" (Abuse resistance → Who is in charge). The commit `voice_kick` was
  made for this, but `voice_mute` was not.
- **What happens:** A moderator's `voice_mute{on: true}` on a member below
  them succeeds wherever that member is. The member is gagged in the hidden
  channel, the gag is logged, and the hidden channel's audience sees
  `gagged`. Confirmed with a scratch test (Mia in a `u:{mia}` voice channel
  receives `voice_state{gagged: true}` after the moderator's mute). There is
  no information leak: the gag is a per-person flag and the answer does not
  depend on where she is. This is a gap in authority.
- **Failure scenario:** A moderator who is not admitted to the admins'
  `#ops` voice channel can silence a regular member who was invited into it.
- **Known gaps?** No.
- **Suggested fix:** Decide whether a gag belongs to the person (it lasts
  across channels, `app.rs:330`) or to the channel. If to the channel, apply
  the `VoiceKick` check whenever the target is in voice. If to the person,
  say in "Roles" that a moderator's mute reaches every channel.
- **Suggested test:** `a_moderator_does_not_mute_in_a_voice_channel_they_cannot_see`,
  next to the existing `a_moderator_does_not_reach_into_a_voice_channel_they_cannot_see`
  (`protocol.rs:6449`).

### R07-7: Requests that change nothing are still logged and broadcast

- **Severity:** low
- **Where:**
  - `acl_set` with the list that is already set: `ws.rs:2202-2224` (no
    comparison; `db::set_acl` deletes and reinserts). Logged, then
    `resync(None)`.
  - `group_update` with the same name and colour: `ws.rs:2248-2271`. Logged,
    then `resync(None)`.
  - `channel_update` with `position` equal to the current one: `ws.rs:2187`
    only rejects `position.is_none()`. Logged, positions shifted, then
    `resync(None)`.
  - `set_name` with the same name and `set_avatar` with the same picture:
    `ws.rs:1355-1363` and `929-939`. Each broadcasts `member` to everyone
    (`set_card` compares, `ws.rs:950`).
  - `ban` with `purge` that deletes nothing: `ws.rs:2020-2025` still
    broadcasts `purged` to every member.
- **Rule broken:** "A request that changes nothing is not broadcast and not
  logged" (CLAUDE.md; rule 5).
- **What happens:** Confirmed with a scratch test for `acl_set` and
  `group_update`. Repeating the same request is acknowledged with `acted`,
  writes a new audit entry and sends a fresh `ready` to every online member.
- **Failure scenario:** An admin's client that re-sends its settings form, or
  an admin who repeats it on purpose, makes the server send everything to
  everyone once per action token. That is the gap 12 cost: about 7 ms per
  person online per resync, with the whole server waiting behind it. It also
  fills the audit log, which never shrinks (gap 7), with entries that state
  nothing.
- **Known gaps?** No. It makes gaps 7 and 12 worse.
- **Suggested fix:**
  - Compare before committing: the current `acl(channel)[perm]` against
    `subjects`; the group's name and colour; the current `position`. Refuse
    with "Nothing to change." as the other actions do.
  - For `set_name`/`set_avatar`, return whether anything changed, as
    `set_card` does.
  - Broadcast `purged` only when rows were changed.
- **Suggested test:** `saying_an_access_list_again_changes_nothing`. A second
  identical `acl_set` is refused, the audit count is unchanged, and Mia gets
  no `ready`. The same pattern applies to the others.

### R07-8: `presence.active_at` shows activity in private channels and conversations

- **Severity:** info
- **Where:** `server/src/ws.rs:600-607` touches `active_at` on every
  `send`/`eph`/`voice_join`, whatever the channel. `presence_get`
  (`ws.rs:911-928`) gives it to any member about any member, costing only
  the general request budget.
- **Rule broken:** None as written. The `Presence` doc says "when they last
  did something". It is noted because the rest of `presence` was narrowed to
  what the reader may see (the `voice` field is hidden for hidden channels).
- **Failure scenario:** A member polls `presence_get` for two people once a
  second. Matching jumps of `active_at` with no new message in any channel
  the poller sees shows the two are writing to each other in a conversation
  or private channel.
- **Known gaps?** No.
- **Suggested fix:** Either round `active_at` (to a minute, say) and put
  `presence_get` on the `reads` budget, or touch it only for activity in
  channels without a view list. Otherwise write the behaviour down.
- **Suggested test:** If it is changed, a member's message in a conversation
  does not move the `active_at` that a third member reads.

### R07-9: A member who leaves stays in voice until their connection is torn down

- **Severity:** info
- **Where:** `server/src/ws.rs:1862-1884` (`Action::Leave`):
  `close_user(&me.id, None)` with no `voice_kick`. Compare `remove`
  (`ws.rs:1833-1849`), which calls `voice_kick` first.
- **Rule broken:** Authority is "from what the database says now". Until the
  `Leaving` task (`ws.rs:235-260`) gets its turn and calls `unregister` →
  `voice_leave`, the engine keeps forwarding media to and from a key that is
  no longer a member. The `voice_state` of a non-member stays in others'
  rosters for that time.
- **Failure scenario:** The window is short (one turn plus the writer's
  flush, at most about 5 s, `ws.rs:158`). It is listed because kick and ban
  close the window and leave does not.
- **Known gaps?** No.
- **Suggested fix:** Call `app.voice_kick(&me.id, "left")` in the `Leave`
  branch before `close_user`.
- **Suggested test:** `leaving_ends_voice_at_once`. The others get
  `voice_state{channel: null}` before or with the `member{gone}` frame.

### R07-10: The `regular` role lets moderators widen channel access, and the docs disagree with the code

- **Severity:** info
- **Where:**
  - `server/src/proto.rs:152-160` (`Role::Regular` between `Member` and
    `Mod`).
  - `ws.rs:1888-1895` ("Moderators give and take 'Mitglied'").
  - `app.rs:158-165` (`r:regular` names everyone with role ≥ regular).
  - `cases.rs:6-7` and `app.rs:1573-1595` (earning goes by role ≥ regular;
    the group is not consulted).
- **Rule broken:** "Roles" names four rungs (owner, admin, mod, member) and
  says that setting "who may do what in a channel" is an admin's. "Cards and
  cases → Who earns" says earning goes by the owner's group, with
  `NEEDS_COMPANY` true.
- **What happens:**
  - An admin can set a channel's view list to `r:regular`. A moderator can
    then grant or revoke access to that channel by promoting or demoting
    members, because `role` changes to `regular` need only `Mod`. Each change
    is logged and resyncs the target.
  - `cases_group` is still sent in `ready` and still set by the `cases`
    action, but it no longer decides anything.
- **Known gaps?** No.
- **Suggested fix:** Add `regular` to "Roles", together with what a moderator
  thereby controls. Bring "Who earns" up to date, or restore the group check.
  If moderators should not reach access lists through roles, either refuse
  `r:regular` in `check_subjects` or require `Admin` for `regular` changes.
- **Suggested test:** If kept, `a_moderator_opens_a_regulars_channel_by_making_a_regular`,
  so that the behaviour is pinned down on purpose.

### R07-11: Small counters and ids that leak a little

- **Severity:** info. All are listed for completeness, and none needs urgent
  work.
- **Audit log.** `audit_log` (`db.rs:1132-1176`) returns shown entries with
  their global `seq`. A moderator sees gaps where admin-only entries (ACLs,
  groups, server settings, gifts) lie, and so learns how many such actions
  happened and when. This is like gap 14 for the log.
- **`purged.since_seq`** (`ws.rs:2020-2025`) goes to every member and is the
  newest server-wide `seq` before the cutoff, including private channels and
  conversations (`db.rs:2193-2197`). This falls under gap 14.
- **Table ids** (`tables.rs:108`). `table_join` with an id that is taken by a
  table in another channel, possibly a hidden one, is refused `not_found`,
  while a free id makes a table. Someone who knows an id can tell that it is
  in use somewhere. Ids come from invitations, so this needs the id first.
- **Channel positions.** These are server-wide integers
  (`db.rs:2081-2104`), so gaps in the positions one sees hint at hidden
  channels between them.
- **`/api/file/{hash}`** (`web.rs:50` → `avatar`) serves soundboard files to
  anyone with the hash, without a key. `ready` hides sounds above one's role
  (`ws.rs:536-540`), but a member who was demoted, or anyone given the hash,
  can still fetch them. The hash is a capability, so this is acceptable if
  written down.
- **Known gaps?** Partly 14.
- **Suggested fix:** Mention the audit seq and `since_seq` under gap 14. The
  rest needs no change.

## 3. Outbound data path inventory

| Frame / response | Who receives it | Where permission is decided (now, from DB) |
|---|---|---|
| `challenge`, `/api/info` | anyone | public by design (`server_info`, `app.rs:470`) |
| `ready` (login, resync) | the member's own sessions | `ready_for` (`ws.rs:501-549`): channels filtered by `can(View)`, `can` per perm, `voice_states(me)` filtered by `allowed(View)` (`app.rs:986`), sounds by role, `storage` for admins only, `cases`/`dms`/`prefs`/`blocked` the member's own. `members` and `groups` go to all, by design (gap 6) |
| `members` (DM peer names) | own sessions | `dm_peer_names` (`ws.rs:574`): only one's own peers |
| `member` | everyone | `broadcast` (`app.rs:727`): facts about the server, by design |
| `server` | everyone | `broadcast` |
| `channel` (create) | `viewers(id)` | `broadcast_channel` → `viewers` (`app.rs:768`), then resync of all |
| `channel_deleted` | audience computed before deletion | `ws.rs:2313-2336` |
| `message`, `edited`, `deleted`, `reaction`, `file_changed` | `viewers(channel)` | `broadcast_channel`. `viewers` is the same rule as `allowed(View)`: DM: the two; admins always; list or default list (`db.rs:1390`); nothing for a missing channel |
| `dm` (first message, archive, open) | the peer, or one's own sessions | `ws.rs:2846`, `1297`, `1233` |
| `history`, `messages` | the asking session | `self.channel(.., View)` per request (`ws.rs:1137`, `1170`); `around` must be in the same channel |
| `reactions` | the asking session | `message_ref` and then `channel(View)`, refused as `not_found` either way (`ws.rs:1341`) |
| `read`, `notify`, `dm_settings` | own sessions | channel `View` per request; `set_read` clamps to the channel's own newest `seq` (`db.rs:1465`) |
| `presence` | the asking session | any member; `voice` cleared if the reader cannot see the channel (`ws.rs:911`). See R07-8 |
| `voice_state` | `viewers(channel)` | `broadcast_channel` in every voice path (`app.rs:1077`, `1146`, `1186`, `1226`, `1248`, `1270`, `1304`). See R07-2 for the old channel on a move |
| `voice_answer`, `voice_offer`, `screen_codecs`, `voice_closed` | the session in voice | `on_voice_event` checks the stay's `tag` (`app.rs:1361`) |
| media (RTP) | same voice channel; video to opted-in viewers | `voice.rs`; `voice_reconcile` on every resync (`app.rs:1034`) |
| `eph`, `eph_piece`, `eph_end`, `eph_ack`, `eph_sent` | online sessions of `audience(channel)` without blockers | `eph_send` (`ws.rs:2925`); pieces check the sender again and drop recipients that lost the audience per piece (`ws.rs:3030-3062`). See R07-3 |
| `poke`, `poked` | the receiver's sessions, or the sender | membership, online, block and `dm_open` (`ws.rs:1639-1700`) |
| `table`, `table_data` | the seated sessions | sitting at the table; the sender's `View` per `table_send` (`ws.rs:1519-1557`); `tables_reconcile` on resync |
| `cases`, `case_opened` | own sessions, or the asking session | `tell_cases` (`app.rs:1629`) |
| `invites`, `bans`, `member_info` | the asking moderator | `require(Mod)` (`ws.rs:853`, `861`, `900`) |
| `audit` | the asking moderator or admin | `require(Mod)` + `audit_shown` (`ws.rs:3320`): unscoped people actions; channel-scoped entries only for seen channels. See R07-11 |
| `acl` | the asking admin | `require(Admin)` + `managed` (`ws.rs:1302`) |
| `files` (list) | the asking session | `files_channel`: `ManageMessages`, no DMs (`ws.rs:665`) |
| `file_ticket` | the asking session | `channel(Send)` + `Attach`, no DMs (`ws.rs:1562`) |
| `purged` | everyone | moderator ban with purge. See R07-7 and R07-11 |
| `invite`, `acted` | the asking session | the action's own check |
| `error` | the asking session | see "Checked and upheld"; R07-4 and R07-5 for the exceptions |
| `GET /f/{hash}/{name}?k=` | holder of a live download key of a member | `key_owner` (member now) + `channels_of_blob` + `allowed(View)` per request; 404 for every refusal (`web.rs:247-270`) |
| `GET /api/avatar|file/{hash}` | anyone with the hash | none, by design (content-addressed). See R07-11 |

## 4. Missing tests

Each of these belongs in `server/tests/protocol.rs`, where a client
misbehaves:

1. Moving between voice channels tells the old channel's audience (R07-2).
2. `eph_sent.to` does not change when a recipient blocked the author
   (R07-3). The current test asserts the leak (`protocol.rs:7449-7451`).
3. `file_delete`/`file_move` of a file in a hidden channel gets the same code
   as an unknown id (R07-4).
4. Mention probes with a bad signature get the same answer whoever is named
   (R07-5).
5. A moderator's `voice_mute` in a voice channel they cannot see (R07-6),
   whichever behaviour is decided.
6. A repeated `acl_set`, `group_update`, `channel_update{position: same}`,
   `set_name`, `set_avatar` and an empty purge do not log or broadcast
   (R07-7).
7. The server picture and sound changes are signed and appear in the audit
   log, and the unsigned frames are refused (R07-1).
8. `leave` ends voice at once (R07-9).
9. A test that demoting an admin while frames of a now-hidden channel are
   queued sends nothing of that channel after the new `ready`. This holds by
   construction today (one turn), but it is not pinned down.
10. `presence_get` for someone in a DM-only burst of activity (R07-8), if the
    behaviour is changed.

## 5. Checked and upheld

- **Who may view is decided once.** `allowed` and `viewers` agree: DMs are
  the two members only, admins always, and the list falls back to the
  server's default list (`db.rs:1390-1402`). A missing channel goes to
  nobody (`app.rs:778-780`). Covered by
  `what_is_said_in_a_channel_goes_to_exactly_those_who_may_view_it`.
- **Admins and conversations.** Owner and admins never reach a conversation:
  `allowed` returns early for DMs (`app.rs:820-830`). History, reactions,
  `read`, files, purge (`db.rs:2199-2218`, `kind = 'dm'` excluded) and the
  audit log all hold to that.
- **Every per-request read checks `View` again from the database.** This
  covers history, `messages_get`, `reactions_get`, `read`, `notify_set`, the
  table send and ephemeral pieces. Messages in another channel, deleted
  messages and nonexistent ones get the same `not_found` (`message_ref`
  filters `del_ts`; the channel is compared).
- **Losing access.**
  - Every change to roles, groups, lists and channels resyncs the affected
    members inside the same turn.
  - `voice_reconcile` takes people out of channels they can no longer see
    and updates `listen_only`/share.
  - `tables_reconcile` takes people off tables.
  - Ephemeral pieces drop recipients who lost access.
  - Frames already queued before the change were visible when they were
    queued. Nothing is queued between the commit and the resync, because both
    happen in one turn.
- **Removal.**
  - Kick and ban call `voice_kick`, broadcast `member{gone}`, drop the
    download keys and end the connections after the reason
    (`app.rs:856-871`). `Out::Close` stops the writer, so frames pushed after
    it are never written.
  - `dispatch` refuses and closes for anyone no longer a member (`ws.rs:775-780`).
  - Access lists naming only the removed member go to `r:admin`, never empty.
- **Role ladder.**
  - `below` and `member_below` (`ws.rs:1794-1808`) refuse self and anyone of
    equal or higher rank.
  - `role` changes refuse a target of rank ≥ one's own and giving a rank ≥
    one's own. Owner handover requires the owner and a signature.
  - Message deletion by others needs `ManageMessages` and outranking, and is
    logged with the moderator's signature.
  - File management follows the same rule.
  - A timeout blocks every action except `leave`.
- **Voice.**
  - `voice_kick` refuses a hidden channel in the same words as "in none".
  - `presence.voice` is hidden for hidden channels.
  - `screen_watch` requires both people to be in the same channel.
- **Error wording.**
  - `channel()` refuses hidden and missing channels alike (`ws.rs:651-660`).
  - `reactions_get` and `history{around}` do the same for messages.
  - `table_join` does the same for tables bound elsewhere.
  - `files_channel` returns `forbidden` for every channel it refuses.
  - The download refuses with 404 everywhere.
- **Read marks.** These cannot be pushed past the channel's own newest `seq`,
  so they do not reveal the server-wide `seq` (`db.rs:1465-1480`).
- **Moderators and the audit log.** Moderators see only people actions,
  entries scoped to channels they see, and `message_delete` in those
  channels. ACL, group, server, table and case-gift entries are hidden from
  them (`ws.rs:3320-3336`), and the `scope` column is not sent.
- **`ready.storage`** is sent to admins only. Sounds above one's role are left
  out of `ready`.
- **Deduplication.** Voice mute/unmute, `voice_state`, `screen_stop`,
  `set_card`, `case_wear`, `role` to the same role, `tables`/`cases`
  settings and `channel_update` name/topic all refuse a request that changes
  nothing, or stay silent.

## 6. Open questions

1. Is the audience of a restricted channel secret from the members who see
   it (R07-5)? The answer decides the fix and whether `eph_sent.to` in a
   restricted channel (the number of online viewers) is also a leak.
2. Is a moderator's voice mute a matter of the person or of the channel
   (R07-6)?
3. Moderators lift any ban (`ws.rs:2034-2040`), including bans that an admin
   or the owner made of a former moderator. "Roles" says moderators "lift
   bans", but the rule "act only on someone below you" has no rank to compare
   once the person is gone. Is that intended?
4. Should `regular` be a rung of the ladder that moderators control, with the
   reach into access lists that `r:regular` gives them (R07-10)? Is the
   change in who earns cases (by role, not by group) the intended one, so
   that the docs and `cases_group` should follow?
5. Should `presence` stay readable about everyone at the general request
   rate (R07-8)?
