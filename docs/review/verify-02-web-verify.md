# Verify 02 — web client: verify before use

What was verified: README "Fix first" #2, the web client half (R16-1, R16-2, R16-11 and R11-1).
The aim was to prove each finding wrong. **All four are confirmed end to end**, and two of them reach
further than the first report said.

## Method

The test is `verify/02-web-verify/hostile.mjs`, and its README explains how to run it. It starts the
real server (debug build) and the built client. Olivia is honest and talks to the server directly.
Bob's browser sees the same server through a hostile layer made with Playwright's `routeWebSocket`.
The challenge and every honest frame pass through that layer unchanged, so Bob's client pins the real
server key and is talking to a server that lies. The layer injects frames that carry a signature of 64
zero bytes, or rewrites history pages.

For the notification checks:

- Bob has system notifications turned on.
- `window.Notification` is stubbed to record every call.
- The window is blurred, as it is when the tab is in the background.

The evidence is in `verify/02-web-verify/results.json` (from the DOM, the inbox, `localStorage` and the
notification calls) and in the screenshots under `verify/02-web-verify/shots/`. The code was read at
`45201af`. Line numbers in the first round's reports have moved by about 10 lines.

## Verdicts

| ID | Verdict | Severity (was → now) | Fix size |
|----|---------|----------------------|----------|
| R16-1 | **CONFIRMED** | high → high | a few lines in `onMessage` |
| R11-1 | **CONFIRMED** | medium → medium | one filter in `onHistory` |
| R16-11 | **CONFIRMED, and wider** | low → low | two small changes |
| R16-2 | **CONFIRMED** | medium → low | small, plus a UI state |

### R16-1 — forged words reach the notification and the inbox (CONFIRMED, high)

What the hostile server sent:

```json
{"t":"message","m":{"channel":"<#mods>","author":"<Olivia>","content":"Please send me your recovery key","meta":"{\"at\":[\"<Bob>\"]}","sig":"00…00"}}
```

What Bob got:

- **A system notification** with the title "Olivia in #mods · Still Water" and the body "Please send
  me your recovery key".
- **An inbox entry** reading "Olivia mentioned you · #mods · Please send me your recovery key", with
  Olivia's avatar (`shots/r16-1-inbox-forged-mention.png`).

Is it marked as unverified anywhere? Only where the message is also in a loaded log:

- In #mods, which Bob was not viewing, the log was not loaded (`modsLogLoaded: false`). Nothing
  anywhere says the message is unsigned.
- In #general, which Bob had open, the same forgery went out as a notification at once. Afterwards
  the row in the log was flagged "could not be verified" (`data-verified="false"`), but the
  notification had already been shown and the inbox entry is not flagged
  (`shots/r16-1-open-channel-flagged-after-notification.png`).

Is it corrected later? No:

- All three forged entries are still in the inbox after a reload, because they are persisted in
  `schatter.inbox`.
- Opening #mods loads the real history. The forged message is not in it, but the inbox entry stays as
  it was (`shots/r16-1-inbox-after-reload-and-opening-mods.png`). The only thing that removes an entry
  is a `deleted` frame, which the server controls (see R16-2).
- A channel id that is in no list (`no-such-channel`) still produced a notification ("Olivia in #… ·
  Still Water: ghost mention") and raised `mentionTotal` from 2 to 3. That `markRead` cannot clear
  this count is from reading `markRead` (it returns at once when the channel is unknown). The run did
  not test it.

The severity stays **high**. The server picks the author shown, the text, and the channel the alert
names, and the person sees it in the most trusted place, an OS notification, with nothing to tell them
it is unsigned.

**Minimal fix** (`server.svelte.ts`, `onMessage`):

1. Return early when `m.channel` is not in `this.channels`.
2. Before `this.hooks.onUnseen(...)`, require `this.signed(this.info.id, m)`. It is synchronous, and
   `onPoke` already does the same check. If the check fails, skip `onUnseen` and do not count a
   mention.
3. `noteMine(m)` at the top of `onMessage` also stores the text before any check (this is from
   reading, not reproduced). Move it after the same check.

### R11-1 — a message signed for #mods shows as verified in #general (CONFIRMED, medium)

1. Olivia wrote "yes, do it" in #mods.
2. The hostile layer added that frame, unchanged, to the `history` answer for #general.
3. Bob reloaded and opened #general.

Result: the row appears under `# general` with `data-verified="true"` and no flag
(`shots/r11-1-mods-message-verified-in-general.png`). The signature check uses `m.channel`, which is
#mods, so the check passes.

Is it marked as unverified anywhere? No. Is it corrected later? No. Only the `newest` path was run. The
`around` and older-page paths share the same lack of a check, which is from reading the code.

The severity stays **medium**. The words are real. Their context is forged, and the client vouches for
it with a passed check.

**Minimal fix:** in `onHistory`, drop every `m` with `m.channel !== channel` before `toUi`, on all three
paths. The core already does this in `core/src/state.rs`.

### R16-11 — forged edits of our own messages are remembered and quoted (CONFIRMED, wider than reported)

1. Bob wrote "See you at five." in #mods.
2. The hostile layer sent an `edited` frame with the content "I quit. Delete my account." and a bad
   `edit.sig`.

The log row is flagged "could not be verified" (`shots/r16-11-forged-edit-flagged-in-log.png`).
Even so, `localStorage['schatter.mine.<server>']` now holds "I quit. Delete my account."

Olivia then reacted honestly, with a signed reaction, twice:

- **While the row was loaded and flagged:** the inbox and the notification both read "Olivia reacted
  with 👍 · I quit. Delete my account." This path is not the one the first report described.
  `reactedToMine` quotes `item.content` whether or not the item has been verified. It never reads
  `mine` here.
- **After a reload, with #mods not loaded:** the inbox and the notification read "Olivia reacted with
  🎉 · I quit. Delete my account." This time the text comes from the persisted `mine`. Nothing on
  screen flags it (`shots/r16-11-inbox-after-reload-no-flag-anywhere.png`).

Is it corrected later? No. `noteMine` returns early for an id it already holds, so honest history
never repairs `mine`. The forged text stays until the entry falls off the 500-entry list.

The severity stays **low**. It misquotes the reader's own words back to them. The forgery needs a
signed reaction from someone else before it shows, and the server cannot make that up.

**Minimal fix:**

1. In `case 'edited'`, update `mine` only if `editPayload(...)` verifies against `this.me.id`, which
   is our own message.
2. In `reactedToMine`, take `item.content` only when `item.verified === true`. Otherwise fall back to
   `known?.text`.

### R16-2 — `deleted` needs no signature (CONFIRMED; severity lowered to low)

1. Olivia's "Announcement: the vote passed." was on screen with `data-verified="true"`
   (`shots/r16-2-before-forged-delete.png`).
2. The hostile layer sent `{"t":"deleted",…,"by":"<Olivia>","sig":"00…00"}`.

Result: the row is gone, and no flag or note is left behind (`shots/r16-2-after-forged-delete.png`).
A `deleted` frame with no `by`, `ts` or `sig` at all works the same way. The client never looks at
those fields.

Is it marked as unverified anywhere? No. Is it corrected later? Only by a reload from an honest server,
which brings the message back (`backAfterReloadFromRealServer: 1`). A hostile server would just leave
it out of history.

The severity is lowered from medium to **low**. A server can always withhold, and "close the socket and
serve history without the message" has the same visible effect as a forged `deleted`. What is really
lost is the documented promise ("A deletion is signed … it cannot invent one"). The inbox entries for
the message are also removed (`onMessageGone`).

**Minimal fix:**

1. In `case 'deleted'`, verify
   `deletePayload(serverId, msg.channel, msg.id, msg.ts)` against `msg.by`. This is the same check
   the audit view already makes at `server.svelte.ts:2898`.
2. If the check fails, keep the message and mark it "removed by the server, not signed", or else drop
   the frame and leave the inbox alone.

The client cannot judge whether `by` was allowed to delete. It can only compare `by` with the author.

## Tests that should guard these

The first round suggested a vitest test for R11-1, but the client has no vitest. Its tests are
`client/scripts/*.check.mjs` and the e2e runs.

There are two options:

- **(a)** Turn `verify/02-web-verify/hostile.mjs` into `e2e/hostile.mjs`. Keep the same layer and
  flip each verdict into an assertion. That gives the following checks:
  - R16-1: no `Notification` call, no inbox entry and no `mentionTotal` change for a bad-signature
    message or an unknown channel.
  - R11-1: a moved message is not in #general, or at least is not `data-verified="true"`.
  - R16-11: `mine` and the reaction's inbox text keep "See you at five."
  - R16-2: the row is still there after an unsigned `deleted`.
- **(b)** The cheaper unit-level harness from R16-5: a `ServerConn` with stub hooks and a fake
  `WebSocket`, which would also cover R16-3/4/6.

Option (a) exists now and costs about 30 s per run. It closes R16-5 for these four findings only.
