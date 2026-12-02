# Verify 06: tables, voice mute, unsigned admin changes

Verifier 6 of 8, December 2026. Adversarial pass over README "Fix first"
#11, #16 and #18. Nothing was fixed. Each finding has a test in
`server/tests/protocol.rs` (the `verify_*` tests at the end, with a helper
`audit_len`). The ignored tests assert what the rules and
`docs/ARCHITECTURE.md` say, so they fail on the current code and will pass
once it is fixed.

Run:

```bash
RUST_BACKTRACE=0 cargo test -p schatter-server --test protocol -- --include-ignored verify_
```

```
test verify_r19_2_a_timed_out_member_sends_nothing_to_a_table ... ok
test verify_r19_2_a_timed_out_member_is_taken_off_tables ... FAILED
test verify_r04_1_a_voice_mute_survives_a_restart ... FAILED
test verify_r07_1_server_picture_slots_and_soundboard_are_logged ... FAILED
```

`cargo fmt --all` and `cargo clippy --workspace --all-targets` are clean.
The default suite stays green: the three failing tests are `#[ignore]`.

| Finding | Verdict | Test | Severity (was → now) |
|---|---|---|---|
| R19-2 | **PARTLY** (receiving: confirmed; sending: refuted) | `verify_r19_2_a_timed_out_member_is_taken_off_tables` (ignored, fails); `verify_r19_2_a_timed_out_member_sends_nothing_to_a_table` (guard, passes) | high → **medium** |
| R04-1 | **CONFIRMED** | `verify_r04_1_a_voice_mute_survives_a_restart` (ignored, fails) | medium → medium |
| R07-1 / R02-5 | **CONFIRMED** (all five frames; gap 10 covers only part, and none of the audit side) | `verify_r07_1_server_picture_slots_and_soundboard_are_logged` (ignored, fails) | medium / low → **medium** |

---

## R19-2: a timed-out member stays at tables

**Verdict: PARTLY.** The receiving half is confirmed. The sending half is
refuted: a timed-out member can no longer send.

**What I tried, as an attacker would.** In both tests the owner and Mia sit
at table T1, then the owner times Mia out for an hour.

- *Sending (guard, passes).* `table_send` from Mia is refused with
  `timed_out` (`ws.rs:1523`, `active(me)?`), and the owner receives no
  `table_data`. `table_join` of a second table is refused with `timed_out`
  as well (`ws.rs:1495`). This half of the documented rule holds.
- *Receiving (ignored, fails).* After the timeout, and even after Mia's
  refused `table_send` (the document says "whoever cannot is taken off and
  told"), the owner sends `secret move`. Mia receives it:

  ```
  panicked at server/tests/protocol.rs:9683:5:
  R19-2: timed-out member still receives table_data: Some(("35f47838…", [115, 101, 99, 114, 101, 116, 32, 109, 111, 118, 101]))
  ```

  She is not told she was taken off, and the others still see her seated.
  The seat holds until she leaves, loses `View`, or disconnects.
  `tables_reconcile` (`app.rs:1506-1523`) checks `View` only, so no resync
  takes her off either. The timeout action (`ws.rs:1931-1957`) kicks her
  from voice but does not touch tables.

**Why medium, not high.** She cannot send, join, or start anything. What she
keeps is reading the game moves of a table she already sat at, in a channel
she may still see, since a timeout does not take `View`. The message history
of that channel stays readable to her too. The real harm is the seat: a game
that waits for her (pool waits for a shot) is stuck until she leaves. The
others are not told she cannot play. The document is also wrong, and the
rule "Do not pass on what would mislead an honest client" applies: the
other clients show her as a player.

**Minimal fix.**
1. In `Action::Timeout`, when `until.is_some()` and the commit changed
   something, call
   `app.tables_take_off(|_, _, seat| seat.user == user)` next to
   `app.voice_kick`.
2. In `table_send` and `table_join`, when `active(me)` fails, take that
   user's seat at `id` off before returning `timed_out`. This matches the
   documented "taken off and told", and covers a timeout committed by
   another server process, or one that raced the action.
3. Optionally, have `tables_reconcile` treat `muted_until.is_some()` like a
   missing `View`. It already loads the member.

Then un-ignore the test.

**Known-gaps wording, if it is listed instead of fixed.** Add to gap 21:
"A timeout stops a member sending to a table but does not take them off
it: they keep receiving its frames and keep their seat until they leave,
lose sight of the channel or disconnect." Also correct ARCHITECTURE.md
:1239-1240 to "whoever may no longer see it is taken off; whoever is timed
out is refused".

## R04-1: a moderator's voice mute is forgotten on restart

**Verdict: CONFIRMED.**

**Test.** A server is started in a fixed data dir. Mia joins the voice
channel with the Chrome offer fixture, and the owner mutes her
(`voice_mute on`): the owner sees `gagged: true`, and the audit log has one
`voice_mute`. A second server is then started on the same data dir
(`restart_in`, as in the existing tables-restart test). Both reconnect, and
Mia joins voice again. The audit log still holds exactly that one
`voice_mute` entry, with no lift. The `voice_state` the moderator receives
is:

```
R04-1: mute lifted by the restart: {"channel":"5f04…","deafened":false,"muted":false,"screen":false,"user":"7e07…"}
  left: Null
 right: true
```

**What a restart does to the muted member.** Every voice connection ends
with the process. The member rejoins unmuted: `gagged` is absent from their
`voice_state`, from everyone's `ready.voice`, and from their own client.
The server forwards their microphone and lets them `screen_start`.

**Does the moderator see it?** Only indirectly. The moderator's client gets
an ordinary `voice_state` without `gagged`, so the "muted by a moderator"
marker is simply gone. No notice says a restart lifted it. The audit log
still ends on "mute on", so a moderator who checks the log is misled. That
breaks "Do not pass on what would mislead an honest client". The moderator
can mute again: `voice_gagged` is false, so the action is accepted and a
second entry is logged.

**Documented as intended?** Only in a code comment, `app.rs:270-273`:
"Lasts until lifted or a restart. ponytail: in memory only, so restarting
the server (every update does) lifts all of these mutes." It is a known
shortcut, not a decision. ARCHITECTURE.md never says it: the Voice section
(:677-681) describes `gagged` with no lifetime, and no Known gap mentions
mutes or restarts. CLAUDE.md requires gaps to be listed there. A timeout
(`muted_until`), the alternative a moderator has, is stored and survives a
restart.

**Severity: medium**, unchanged. Every update restarts the server, and the
log disagrees with reality afterwards.

**Minimal fix.** Add a column `voice_gagged INTEGER NOT NULL DEFAULT 0` to
`users`, next to `muted_until`. In `Action::VoiceMute`, write it inside the
same `commit` (`self.commit(audit, |tx| db::set_voice_gagged(tx, &user, on))`).
`voice_gagged()` and `voice_join` then read it from the database
(`Member.voice_gagged`) per request. That also satisfies "decide authority
from the database". Keep the in-memory set as a cache only, or drop it.
Then un-ignore the test.

**Known-gaps wording, if listed instead.** "A moderator's mute in voice is
kept in memory only. A restart, which every update is, lifts it without a
word, while the audit log still shows it in force. A timeout is kept."

## R07-1 / R02-5: icon, sound slots and soundboard: unsigned and never logged

**Verdict: CONFIRMED** for all five frames.

**Test.** The owner reads the length of the audit log. Then, all by plain
unsigned frames, the owner:

- sends `set_icon` (Mia is told by a `server` frame);
- sends `sound_slots` 0/0/0 (Mia gets a full `ready`);
- sends `sound_add`, then `sound_update` (rename), then `sound_delete`
  (Mia gets a `ready` each time).

Every change takes effect and reaches everyone. The audit log then has
the same length:

```
assertion `left == right` failed: R07-1: 0 of 5 server changes were logged
  left: 0
 right: 5
```

None of `ws.rs:1023-1121` calls `commit`/`audited`. The only checks are
`require` (role), `active` (timeout) and a budget. These frames are not
the refused legacy kind either: they are current protocol, and the web
client sends them.

**What gap 10 says exactly** (ARCHITECTURE.md:1388-1395): a relayed login
"sends the frames that need no signature: a name, a picture, blocks, read
marks, and for an admin the soundboard. It cannot write, react, delete or
change the server in their name, which all take the key."

- "a picture" is the member's own avatar (`set_avatar`). The owner's
  server picture (`set_icon`) is not named.
- "for an admin the soundboard" covers `sound_add`/`update`/`delete`, but
  only as frames needing no signature. It says nothing about them missing
  from the audit log.
- `sound_slots` (owner) is not named.
- "cannot … change the server in their name" is false: a relayed owner
  login can replace the server picture every member sees and set every
  role's slots to 0.

**A deliberate exception?** I found no evidence. Actions (:283-294) says
"There is no other way to change the server". The design doc
`everyday-completeness.md` §2.4 lists the legacy unsigned frames to retire
and does not mention these. Line 1293-1294 notes only that "a timeout also
covers the soundboard and the server's picture", which shows they were
seen as server changes. The soundboard was added after `act` (CHANGELOG)
and was not moved onto it. Gap 10 records the signature half of that for
the soundboard, likely after the fact. Nothing records the audit half.

**Severity: medium** (R02-5 said low). Without a relay, only an owner or
admin can do this, so it is about accountability, not privilege. But the
audit log claims to be complete ("can therefore be verified by every
admin"), and gap 10 makes the server picture and the slots reachable
without the key.

**Minimal fix**, in order of cost:
1. *Logged without a signature (small):* in each of the five handlers, write
   an unsigned audit row in the same transaction as the change: kind
   `icon`, `sound_slots`, `sound_add`, `sound_update`, `sound_delete`, with
   the actor and the sound id or icon hash. The audit table already
   distinguishes `sig IS NULL`. Do it only when something changed:
   `sound_update` currently resyncs everyone even when nothing changed.
2. *Signed (the real fix):* turn `icon`, `sound_slots` and the three sound
   operations into `Action`s through `commit`. The bytes go in the frame
   beside the `act`, and the signed act names their SHA-256. Refuse the old
   frames with `unsupported` once clients have moved, as was done for
   `channel_create` and the rest.

Then un-ignore the test, and change its expectation to whatever form the
entries take.

**Known-gaps wording, if listed instead** (replacing the end of gap 10, or
as a new gap): "The server's picture and the sound slots (owner) and the
soundboard (admin) are changed by frames that need no signature, and none
of these changes is written to the audit log. Whoever holds such a session,
relayed as above or not, can change them, and the log does not show who
did."

## Also seen (not verified in depth)

- `sound_update` that changes nothing still runs `resync(app, None)` and
  sends a `ready` to everyone. That breaks "A request that changes nothing
  is not broadcast". `set_icon` with the same picture likewise broadcasts a
  `server` frame. (Related to R07-7.)
