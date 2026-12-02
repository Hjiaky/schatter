# Fixes 03: server voice engine and voice requests

Branch `claude/fix-03-server-voice`. Code and tests are in commit
`c5753ce` ("fix-03: server voice engine and voice requests"). New tests are
in blocks of their own, marked `// fix-03: voice`, at the end of
`server/tests/protocol.rs`, `server/tests/rtc.rs`, the `voice.rs` unit tests
and the top of the `app.rs` unit tests.

I checked each test against its fix by reverting that fix once (a scripted
string revert for each). Every test listed below fails without its fix and
passes with it. The one exception is R04-8, explained there.

## Findings

| ID | Status | Test(s) |
|---|---|---|
| R04-1 | fixed | `protocol.rs::a_voice_mute_survives_a_restart` (V6's `verify_r04_1_…`, no longer ignored, and extended with a leave and rejoin) |
| R04-2 | fixed | `rtc.rs::a_voice_that_says_it_is_muted_is_not_forwarded` (V5's test, no longer ignored), `rtc.rs::a_muted_member_still_shares_their_screen` |
| R04-3 | fixed | `rtc.rs::a_share_started_again_keeps_its_viewers_tracks`, `protocol.rs::a_share_started_again_is_not_announced_again`, `voice.rs::a_new_capture_goes_on_where_the_last_ended` |
| R04-4 | fixed (one residue, below) | `voice.rs::forged_streams_do_not_use_up_a_peers_allowance` |
| R04-5 | fixed | `app.rs::only_an_answer_that_was_asked_for_goes_on`, `voice.rs::sdp_waiting_for_the_engine_is_capped` |
| R04-6 | fixed | `protocol.rs::a_garbage_offer_does_not_end_the_other_voice_connection`, the changed end of `protocol.rs` test at old line 480 (the one that sends `"sdp": "not sdp"`), `voice.rs::an_offer_is_sdp` |
| R04-7 | fixed | `protocol.rs::one_unreadable_member_does_not_keep_others_in_voice` |
| R04-8 | fixed, no failing test | see below |
| R04-9, R07-6 | fixed (decision below) | `protocol.rs::a_moderator_does_not_mute_in_a_voice_channel_they_cannot_see` |
| R07-2 | fixed | `protocol.rs::moving_between_voice_channels_tells_the_old_channel` |
| R07-9 | fixed | `protocol.rs::leaving_ends_voice_at_once` |
| R24-3 | fixed | `protocol.rs::joining_the_same_voice_channel_again_tells_nobody` |
| R24-5 | fixed | `voice.rs::neighbouring_sessions_do_not_start_over_together` |
| R19-16 | docs only | the code stays as it is (105–128). The wording is under "Doc changes needed" |
| R05-7 (voice part) | docs only | the code stays as it is (one new stream every 2 s). The wording is under "Doc changes needed" |

### R04-1: a moderator's mute survives a restart

- Migration 15 adds `users.voice_muted INTEGER NOT NULL DEFAULT 0`
  (`db.rs`). `db::set_voice_muted` writes it in the same `commit` as the
  audit entry. `Db::voice_muted` reads it.
- `voice_mute` decides "Nothing to change" from the database.
  `voice_join` reads the column at every join and passes it to
  `App::voice_join`. The in-memory `Hub::gagged` set is gone, and with it
  the `ponytail` comment.
- Like a timeout, the mute belongs to the person. It is kept when they
  leave the server and come back (`admit_user` does not touch it).
- **Merge note:** another session may also append a migration 15. The two
  are independent `ALTER TABLE`s, so number them in merge order. Nothing
  else depends on the number.

### R04-2: a member's own mute is enforced

V5's `r04-2-fix.patch` is applied as it was. `Cmd::SetDeafened` carries
`muted`, and `propagate` drops `Kind::Voice` from a muted sender. It does
not use `SetGagged`, which would also drop the screen. The second rtc test
holds that a muted member's share still reaches the people who watch it.

### R04-3: a share started again keeps its viewers' tracks

- In the engine, a `ScreenStart` while a share exists sets
  `ScreenIn.carried`. While `want && carried` hold, other peers see the
  share as published (`Published.screen = Some(audio)`), so viewers' tracks
  are not stopped and no new ones are added. The sharer still gets fresh
  receive slots, which the web client's codec switch needs.
- When the new slots open (and no further restart is pending), every
  viewer's screen `TrackOut` of that sharer calls `carry_on`. That resets
  the payload type cache, the sequence base and `told`. The new capture's
  packets go out numbered on from the last one sent (`carry`/`sent_last`),
  so the receiver sees no step backwards.
- If the audio choice changes on a restart, only the audio track is added
  or stopped.
- `App::screen_share` broadcasts `voice_state` only when `screen` changed.
- **Residue (not a gap others pay for):** the sharer's own connection still
  gains 5 line weight per restart, because it gets fresh receive slots, and
  starts over at its threshold. That costs only the sharer. Their rejoin
  costs others what any join costs (gap 13).

### R04-4: forged stream ids do not use up the allowance

str0m 0.25 creates receive-stream state (`map_dynamic` → `expect_stream_rx`)
from the cleartext header, *before* SRTP authentication. So counting after
authentication alone would leave memory unbounded. The fix has three parts:

- `takes_stream` still refuses a new id when the bucket is empty or
  `MAX_STREAMS` is reached, but it no longer spends anything.
- After the datagram has gone through str0m, `tried_stream` spends one unit
  of the allowance only if the datagram came out authenticated
  (`RtcEvent::RtpPacket` seen during that poll, `Peer.heard`).
- An id that does not authenticate is kept on a trial list of at most
  `ON_TRIAL` (16). The oldest is then dropped from str0m with
  `direct_api().remove_stream_rx`. Ids that str0m knew before (from the
  client's offer) are never removed.

**Residue, proposed for Known gaps (with gap 13):** "Someone who can forge a
participant's UDP source address can push that participant's stream ids
that have not yet authenticated off a short trial list. That includes an
RTX stream that has only ever carried padding. Its retransmissions then
need the MID header extension to be mapped again. It cannot use up what
the participant may start, and it cannot grow what the server keeps."

### R04-5: `voice_sdp` is bounded

- `VoicePresence.asked` is set when an `Event::Offer` is passed on to the
  client. `Hub::answer` takes it. `App::voice_answer` passes an answer on
  only if an offer waits, so the engine gets at most one answer per offer
  it made. An unasked answer is dropped silently, as the engine already
  did. An error would show a notice in an honest client in the rare race
  where it rejoins.
- `VoiceHandle` counts the bytes of SDP (offers and answers) that wait in
  the command channel. Above 16 MiB (`MAX_QUEUED_SDP`), `voice_join` is
  refused with `rate_limited` ("Voice is busy. Try again shortly.") and
  answers are dropped. The channel itself stays unbounded. A bounded one
  could drop a `Leave` and leave the engine and the hub disagreeing. Every
  other command is a few bytes and comes from a budgeted request, or from
  one that changes state (`voice_leave`, `screen_stop`).
- `voice_sdp` is deliberately *not* charged `voice_signal`. An honest
  client must answer every offer, however much others churn, or lose its
  connection. The offers bound it instead. The comment in `ws.rs` says so
  now. The comment in `budget.rs` does not, and is listed below.

### R04-6: a `voice_join` that is not SDP

`ws.rs` asks `voice::is_offer` (`SdpOffer::from_sdp_string` in
`catch_unwind`, at most 32 kB) before anything is announced, and refuses
with `bad_request`, `ref: voice_join`. No `voice_state` is sent, and the
member's other voice connection stays. An offer that parses but that str0m
then rejects still gives join, then leave, as before. That is rare and
needs a well-formed offer.

### R04-7: `resync` always reconciles

Each user's `ready` is built in its own closure. The first error is kept,
and `voice_reconcile` and `tables_reconcile` run in every case. The error
is then returned. The test makes one online member's row unreadable
(`muted_until = 'garbled'`) and takes `view` away from someone in voice.

### R04-8: `takes`/`takes_stream` inside `contain`

`takes_stream` now runs inside the `contain` in `handle_datagram`, and
`Peer::takes` (str0m's `match_params`) inside its own `contain` in
`propagate`. **There is no test that fails without it.** No input makes
str0m panic in those calls today, so the wrap cannot be shown from outside.
The review asked for none beyond the existing
`what_breaks_one_connection_costs_that_connection`.

### R04-9 / R07-6: `voice_mute` and what the moderator can see

Decision (the most conservative one that keeps every mute liftable):

- **Muting** (`on: true`) needs the target to be in a voice channel the
  moderator can see, exactly as `voice_kick` does. Someone in a hidden
  channel and someone in no channel both get `not_found`
  ("Voice connection not found"). **Behaviour change:** a moderator can no
  longer mute someone who is not in voice ahead of time.
- **Lifting** (`on: false`) works wherever the member is, or when they are
  in no channel. Otherwise a mute could outlive anyone's ability to lift
  it.
- "Nothing to change" depends only on the stored mute. That is not a
  secret from moderators: `audit_get` shows them every `voice_mute`, since
  it is "about people". So R04-9's one-bit leak is not one, given the audit
  log. The location part (hidden vs none) is now answered the same way.

### R07-2: moving between voice channels

`App::voice_join`, when the previous stay was in another channel, sends
`voice_state{channel: null}` to `audience(old) \ audience(new)`. That is
all online users when the old channel is public, and nobody when the new
one is. Those who see both get only the join, as before.

### R07-9: leaving ends voice at once

`Action::Leave` calls `voice_kick(&me.id, "left")` before the `member{gone}`
broadcast. The reason `left` is one both clients already know as "on
purpose, say nothing" (web `CLOSED_ON_PURPOSE`, native `why == "left"`).

### R24-3: re-joining the same channel

When the previous stay was in the same channel and showed what a fresh
stay shows (not muted, not deafened, no screen, no viewers, same `gagged`
and `listen_only`), no `voice_state` is broadcast. The engine still gets
its Leave and Join, the joiner still gets an answer, and a previous
session on another device still gets `moved`.

### R24-5: the restart stagger

`MAX_LINES - stagger(session)` uses SplitMix64's finalizer of the session
id, mod 24. Neighbouring session ids, which is what people who joined
together have, no longer get thresholds one line apart. The range is
still 105–128.

### R21-2: silent answers (taken over from fix-04)

Not a bug, and no code change. Rule 5 says that what changes nothing tells
nobody, and the review asks only for documentation, which fix-04 wrote.
After R04-5, an unasked `voice_sdp` is still answered with nothing, on
purpose. An error would reach an honest client as a notice in the rare
race where it rejoins. A `screen_watch` of someone in the same channel who
shares nothing is also still answered with nothing. Someone in another
channel, or in none, gets `not_found` as before.

## Protocol changes others can see

All are backwards compatible: no new frame, field or code. Older clients
see the same frames they already handle.

1. `voice_join` with an offer that is not SDP: `error{code: bad_request,
   ref: voice_join}` instead of a `voice_state` join, then
   `voice_closed{negotiation_failed}` and a `voice_state` leave.
2. `voice_join` while the engine is far behind: `error{code: rate_limited,
   ref: voice_join}`.
3. `voice_mute{on: true}` for someone in no voice channel, or in one the
   moderator cannot see: `error{code: not_found}`. Before, it was accepted.
4. A repeated `screen_start` while sharing, or a re-join of the same channel
   in the same state: no `voice_state` broadcast.
5. Moving channels: viewers of only the old channel get
   `voice_state{channel: null}`.
6. `leave` (the action): the member's sessions get `voice_closed{left}`, and
   the others get `voice_state{channel: null}` before `member{gone}`.
7. A self-muted member's microphone RTP is no longer forwarded. A viewer
   whose sharer restarts the share keeps the same m-lines and gets no new
   `voice_offer` for it.

## Check results

- `cargo fmt --all`: clean. `cargo clippy --workspace --all-targets`: no
  warnings (none before either).
- `cargo test --workspace`: all pass. That is 99 server unit tests, 117
  protocol and 5 rtc tests, plus the rest of the workspace.
- `pnpm --dir client build && cargo build`: ok.
- `node e2e/smoke.mjs` and `node e2e/older.mjs`: **both fail at the
  pre-existing `member-…` locator, and the base without this branch fails
  at the same step.** All 35 steps of smoke.mjs before that point pass,
  with and without this branch. They stop at the same
  step, waiting for a `member-<id>` test id the client no longer renders
  (smoke: after "a channel restricted to a group disappears for everyone
  else"; older: after "a message offers no reply, …"). That is the
  pre-existing failure session fix-09 repairs. They should be rerun after
  the merge.
- The client is unchanged, so `pnpm --dir client check/test` was not run.
  Nothing under `native/`, `core/` or `proto/` changed, so the native
  block was not run.

## Doc changes needed

1. `docs/ARCHITECTURE.md` → "Abuse resistance" → **Voice** (around line
   1303), the track cap (R19-16): replace "too many tracks (128, a video
   track counting as four: the size its answers then have)" with "too many
   tracks (between 105 and 128 by weight, a video track counting as four:
   the size its answers then have; the exact number differs from
   connection to connection, so that people who joined together do not
   start over together)".
2. Same paragraph (around line 1310), new streams (R05-7, R04-4): replace
   "A peer starts 32 streams at once and one more every ten seconds,
   because the library keeps something for each." with "A peer starts 32
   streams at once and one more every two seconds, because the library
   keeps something for each. A stream counts only once a packet of it has
   passed authentication. Ids that have not are kept on a short list, and
   the oldest is let go of, so someone who forges a participant's address
   can neither use up what the participant may start nor fill memory."
3. Same paragraph, after "A stopped share is not watched anymore; the next
   one is asked for again.", add: "A share started again while it runs (to
   change codec) comes to its viewers on the tracks they already have; it
   costs them nothing and is not announced again."
4. Same paragraph, offers and answers (R04-5): add "Only an answer to an
   offer the engine made is passed on to it, and offers and answers waiting
   for the engine are capped at 16 MB; past that, joins are refused as
   busy."
5. `docs/ARCHITECTURE.md` → "Voice" (around line 677), after the
   `listen_only`/`gagged` paragraph (R04-1): add "A moderator's mute is
   kept in the database, like a timeout: it outlasts leaving voice, a
   restart and leaving the server."
6. `docs/ARCHITECTURE.md` → "Abuse resistance" → "Who is in charge" (the
   `voice_kick` sentence around line 1294) (R04-9, R07-6): extend to "A
   moderator cannot disconnect or mute someone in a voice channel they
   cannot see, and is told the same as if that person were in none.
   Lifting a mute works wherever the person is."
7. `docs/ARCHITECTURE.md` → "Roles" (line 1099), moderator: "mutes and
   disconnects them in voice" → "mutes (in voice channels they can see) and
   disconnects them in voice".
8. `docs/ARCHITECTURE.md` → "Voice": add "Moving to another voice channel
   is a leave for those who see only the old one; joining the same channel
   again as one was, or starting a share again, tells nobody. Leaving the
   server ends voice at once." (R07-2, R24-3, R07-9).
9. `docs/ARCHITECTURE.md` → Known gaps 13: add "A share that starts again
   costs its viewers nothing; the sharer's own connection gains a screen's
   lines each time." Add the R04-4 residue sentence under R04-4 above, to
   gap 13 or as a new gap.
10. `server/src/budget.rs:87-89` (a code comment, owned by the budgets
    session): `voice_signal` reads "Answers to the server's offers, and
    watching a screen or not". Change it to "Watching a screen or not:
    each makes the voice engine go through a connection's tracks. (Answers
    are not on it: only one per offer the engine made is passed on.)"
11. `docs/testing.md`: the server test counts change: unit +6 (99),
    protocol +8 (117), rtc +3 (5).
