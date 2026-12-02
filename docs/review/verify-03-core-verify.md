# Verify 03: core, verify before use

A verification pass of four findings from the December 2026 review
(README "Fix first" #2, the core and native half): R09-1, R10-8, R10-9 and
R11-3. The task was to try to prove each one wrong and to call it confirmed
only if it reproduces end to end. No code under `core/src`, `native/` or
`server/` was changed.

Each finding now has a test in `core/tests/hostile.rs`, at the end of the
file under "verify before use (review)". Each uses a scripted hostile server
(`saying()`, built on the file's `server()`/`handshake` helpers), is marked
`#[ignore = "open: R…"]`, and fails until its finding is fixed. The ordinary
suite stays green (`16 passed; 0 failed; 4 ignored`).

```
cargo test -p schatter-core --test hostile -- --ignored --test-threads=1
```

| Finding | Verdict | Test | Severity (was → now) |
|---|---|---|---|
| R09-1 | **CONFIRMED** | `an_audit_entry_without_a_signature_is_not_taken_as_the_actors` (`hostile.rs:1389`) | medium → medium |
| R10-8 | **CONFIRMED, as described** (it is a missing mark, not a hole) | `a_deletion_nobody_signed_does_not_take_a_message_away` (`:1439`) | info → info |
| R10-9 | **PARTLY**: it reproduces, but the proposed fix cannot close it | `an_older_edit_does_not_replace_a_newer_one` (`:1485`) | info → info |
| R11-3 | **CONFIRMED** | `a_message_cut_along_other_lines_is_not_verified` (`:1527`) | low → low |

## R09-1: an audit entry without `sig` is never checked — CONFIRMED

**Test output.** The server sends four entries with `"sig": null` and a
moderator as `actor`: (1) a ban, (2) a role change to admin, (3) a
`message_delete` whose embedded `sig` the server made itself, and (4) a
`message_delete` with the moderator's real deletion signature, which is
exactly what an honest server sends.

```
verified: ban, role, forged delete, honest delete = [None, None, None, None]
assertion `left == right` failed: an unsigned entry passed as the moderator's
  left: [None, None, None, None]
 right: [Some(false), Some(false), Some(false), Some(true)]
```

`verify::audit` (`core/src/verify.rs:88-97`; the report's line 243 is out of
date) returns `None` whenever `sig` is missing. The embedded deletion
signature is never looked at, so the core cannot tell a forged entry (3)
from an honest one (4).

**What native shows** (`native/src/ui/dialogs.rs:1829-1833`, read from the
code, not rendered). Each entry is the line "*{actor's name}* {describe(act)}",
e.g. "Mo banned Carol" (`describe`, `:2992`). Under it comes the small line
"{time} · not signed". `None` gets the colour `th.text_3`, the same as
`Some(true)` ("signed"); only `Some(false)` ("signature does not match") is
`th.danger`. So a forged ban in a moderator's name looks like a genuine entry
with the word "signed" swapped for "not signed", in the same muted grey. The
web client (`client/src/components/Moderation.svelte:276-282`) does the same:
three words, no colour at all. I did not render it. `native/tests/screens.rs`
is the X11 multi-monitor capture test and has no dialog fixture, and
`native/tests/look.rs` never opens the moderation dialog. Building native with
Vulkan just to photograph one deterministic text line was not worth it.

**Does an honest server send the unsigned form?** Yes, in two cases:

1. **Every moderator's deletion of someone else's message.** These entries are
   always written with `sig: None` (`server/src/ws.rs:2694-2709`), with the
   moderator's signature over `schatter-del-v1` inside `act`. They are the
   common case, and today they all show "not signed".
2. **Entries from a version that still took unsigned frames**
   (`server/src/db.rs:443-447`: "or by a version that still took unsigned
   frames"; `docs/ARCHITECTURE.md` → Actions). A server that was upgraded can
   still hold these in `audit_log`, and the server serves them as they are.

So the reviewer's fix ("every other unsigned kind → `Some(false)`") is too
blunt. It would paint honest legacy entries red as "signature does not
match", which misleads an honest client the other way.

**Minimal fix.**
- In `verify::audit`, when `sig` is `None` and `act` parses with
  `k == "message_delete"`, return
  `Some(verify::deleted(server_id, channel, id, &e.actor, ts, sig))` using the
  fields inside `act`. Also require the entry's `ts` to equal the embedded
  `ts`, or check against the embedded one only. If `act` does not parse or
  lacks those fields, return `Some(false)`.
- Keep `None` only for other kinds. Both clients must then show it as "only
  the server says so": in the warning colour, worded so it does not name the
  actor as the one who did it, or with the actor's name marked. It must not
  be shown in the same grey as "signed".
- Alternatively, the server could stop serving legacy unsigned non-delete
  entries, and then the core could use `Some(false)` for them. That is a
  protocol decision.
- Expected test values once fixed: `[None, None, Some(false), Some(true)]`
  with the warning display, or `[Some(false), Some(false), Some(false),
  Some(true)]` if legacy entries are dropped. Adjust the ignored test to
  whichever is chosen.

**Guards.** `hostile.rs` → the new test, plus one more line in
`nobody_has_words_put_in_their_mouth` (`:383-386`, which today checks only a
*wrong* `sig`): an entry with `sig: null` in a victim's name must not come out
`None` when its kind is `message_delete`. In `damaged.rs` the `audit` frame
(`:102`) already carries `"sig":null` with `"act":"{}"`. Add a second entry
there whose `act` is a `message_delete` with missing or non-string fields, so
the new parse of `act` is held to "no panic, no `Unreadable` for the frame".

## R10-8: `deleted` and `purged` are applied unsigned — CONFIRMED (info)

**Test output.** A message the author really signed. Then a `deleted` in the
author's name that the server signed, then the message again, then a
`purged` of the author.

```
verified messages in the log after history, deleted, history, purged: [[true], [], [true], []]
assertion `left == right` failed: an unsigned `deleted` took the message away
```

The core does see that the deletion is unsigned (`Frame::Deleted.verified ==
false`, which the test asserts). `State::apply` (`core/src/state.rs:361-367`)
then ignores that and removes the message. `purged` (`:368-380`) carries no
signature at all and removes too.

**Trying to refute it.** A server can always withhold a message. It need not
send it in `history`, and on a reload it simply leaves it out. So a
removal by the server is no new power, and the reviewer's "info" is right.
What is lost is the attribution. `Deleted.by` names the author, and native
does not show who deleted (`native/src/ui.rs:1596-1603` only drops a
preview). So nothing false is shown either: the message just disappears.

**Minimal fix.** A decision, not a code bug. Either document on `State`
that every removal is applied, because the server can hide messages anyway,
or keep a message whose deletion is unverified, with a mark ("hidden by the
server"). `purged` would need the same treatment or a signature. The
ignored test asserts the second choice. If the first is chosen, change the
test to assert the documented behaviour and drop the `ignore`.

**Guards.** The new test. `damaged.rs:92` (`deleted`) already covers
parsing. Add a `purged` line to the frames list if none exists.

## R10-9: older edits can be applied again — PARTLY

**Test output.** The author edits twice (ts 10 "first", ts 20 "second"). The
server sends the second edit, then the first again.

```
content "first", verified true
assertion `left == right` failed: an older edit, replayed, replaced the newer one and shows as verified
```

So the behaviour is as described: `state.rs:344-360` takes any validly
signed edit, whatever its `ts`.

**Why only PARTLY.** The fix proposed in R10-9 ("ignore an edit whose `ts`
is not later than the one held") works only within one session's `State`.
On any reload a hostile server can just serve the message in `history` with
`edit` set to the first edit, or with no `edit` at all, i.e. the original
text with its original signature. `verify::message` accepts both, because
each signature is genuine. Nothing the client holds says a later version
exists. So any earlier version of a message can be shown as verified, and
ordering in `State` closes only the live-replay case. This is the "server
can withhold or reorder" limit (`wire.rs`, comment on `Message.verified`),
and it should be written down as such in the architecture document's Known
gaps ("a signature proves the author wrote this version, not that it is the
latest").

**Minimal fix.** Apply the ordering check in `State` (cheap, and it stops the
live case). Then document the reload case as a known gap. Closing it fully
would need signed edit chains or the author's client remembering its own
latest edit, which is a protocol change.

**Guards.** The new test, which turns green with the ordering check. No new
`damaged.rs` line is needed: `edited` already parses there.

## R11-3: a v1 message can be re-split — CONFIRMED (low)

**Test output.** The author signs v1 text `"3\nyes"` at `ts = 1000`. The
server passes it on once as is and once re-split, as `id =
"msg0000000000000001\n1000"`, `ts = 3`, `content = "yes"`.

```
[("msg0000000000000001", "3\nyes", true), ("msg0000000000000001\n1000", "yes", true)]
a message cut along other lines passed as verified
```

Both come out `verified: true`. Neither `wire.rs` (parsing `Message`) nor
`verify::message` checks that `id` or `channel` are single lines.

**Trying to refute it.** It needs v1 (no `meta`) and a text whose first line
is an integer (a numbered answer, "1", a year). Honest clients still send
v1 when there is no meta. The text is only shortened and never made up, and
the id it comes with is not a valid id. That still breaks "every signature
that passes through is checked" in substance, and "low" is right.

**Minimal fix.** In `verify::message`, `verify::edited` and the other
`verify::*` helpers, return `false` unless `proto::valid_id(id)` holds and
`channel` holds no `\n` (better: is a channel the session knows or a valid
id). Alternatively check it once in `session.rs` before verifying. Also
check `ts` is within `0..=MAX_TIME_MS`.

**Guards.** The new test. In `damaged.rs`, add a `message` frame whose `id`
holds a `\n` (`:42` is the model) and assert it comes out unverified or
unreadable. The same goes for `edited`, `deleted` and `eph`, whose ids feed
signed strings too.

## Summary of what changes the fix

- R09-1: the honest server does send unsigned entries, both for every
  moderator deletion and for legacy entries. The fix is to check the
  embedded deletion signature and to show what remains unsigned as the
  server's word, not to set it to `Some(false)` across the board.
- R10-9: the State fix is right but partial. The reload case needs a line
  in Known gaps.
