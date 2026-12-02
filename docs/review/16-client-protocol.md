# Review 16 — Svelte client: state and protocol handling

Reviewed at `bef43a4` (main). This is a gap report; no code was changed.

## 1. Scope

`client/src/lib/server.svelte.ts`, `protocol.ts`, `app.svelte.ts`, `inbox.svelte.ts`,
`inbox.ts`, `people.svelte.ts`, `retry.ts`, `settings.svelte.ts`, `files.ts`, `cases.ts`,
`actions.ts`, `attention.ts`, and `e2e/{smoke,older,common}.mjs`. Measured against
`docs/ARCHITECTURE.md` ("Protocol v1", "Versions", "Who may see what", "Known gaps") and
`docs/testing.md`. The question each time: what does a hostile or broken **server** do to
this client? (Note that a server can mint as many identities as it wants, so a signature
proves only that *some* key signed something; it does not bound how much arrives.)

Where a claim depends on Svelte's runtime, it was checked against the installed
`svelte@5.57.3` (`svelte/internal/client` `proxy`) in Node.

## 2. Findings

| ID | Severity | Where | Summary |
|----|----------|-------|---------|
| R16-1 | high | `server.svelte.ts:1729-1759`, `app.svelte.ts:391-432` | Notifications and the inbox show a message's text before its signature is checked |
| R16-2 | medium | `server.svelte.ts:1124-1134` | `deleted` is applied without checking the deleter's signature |
| R16-3 | medium | `server.svelte.ts:1841`, `1868-1880` | Channel logs have no end: live messages and history pages pile up |
| R16-4 | medium | `server.svelte.ts:785`, `968`, `744` | Most frames are cast to their TypeScript type, not read; one bad field breaks features for the session |
| R16-5 | medium | `e2e/`, `client/scripts/` | No test plays a hostile server against the web client |
| R16-6 | low | `server.svelte.ts:1110-1115`, `952`, `1150-1164` | Unasked answer frames are kept in maps that have no end |
| R16-7 | low | `server.svelte.ts:1550`, `873` | A server that lets the client in and then drops it is retried every ~1 s, forever |
| R16-8 | low | `server.svelte.ts:1749-1758` | A blocked person's mention still notifies and goes in the inbox |
| R16-9 | low | `inbox.ts:32`, `63` | One server can push every other server's entries out of the 100-entry inbox |
| R16-10 | low | `server.svelte.ts:1069-1097` | Reactions that arrive live are not capped like checked ones (emoji length and count) |
| R16-11 | low | `server.svelte.ts:1040-1045` | An edit changes the remembered text of our message before it is verified |
| R16-12 | low | `server.svelte.ts:1579`, `1757`, `2754` | Ids such as `__proto__` and `constructor` from the server, used as object keys |
| R16-13 | low | `app.svelte.ts:700-712`, `server.svelte.ts:2764-2766` | Browser storage for a server stays after it is removed; the read map grows with every id |
| R16-14 | low | `e2e/older.mjs:34-36`, `176` | `older.mjs` tests two sets of features and leaves several features out |
| R16-15 | info | `server.svelte.ts:1135-1143` | `purged` is the server's word and removes messages that were signed |

### R16-1 — Notifications and the inbox trust text whose signature has not been checked (high)

- **File:line:** `client/src/lib/server.svelte.ts:1729-1759` (`onMessage`), `client/src/lib/app.svelte.ts:134-137`, `391-417` (`notify`), `419-432` (`listUnseen`).
- **Rule broken:** ARCHITECTURE "Messages": "Clients verify signatures again on receipt, so a compromised or malicious server can … not put words in anyone's mouth."
  CLAUDE.md: "Do not pass on what would mislead". A message's signature is checked only once it is in a loaded log (`insertLive` → `queueVerify`, line 1842), and it is checked in a later slice of work. For a channel that is not being looked at, `onMessage` calls `hooks.onUnseen` right away (line 1758). That leads to `notify` (a system notification with `conn.memberName(m.author)` as the title and `m.content` as the body) and `listUnseen` (an inbox entry with the text, saved under `schatter.inbox` and kept across reloads). Nothing checks `m.sig`, and nothing checks that `m.channel` is a channel in the list.
  Pokes (`onPoke`, line 3051) and ephemeral messages (`onEph`, line 2184) do check the signature before anything is shown, so these two paths are the odd ones out.
- **Failure scenario:** A malicious server sends `{"t":"message","m":{"channel":"<dm or any id>","author":"<the owner's key>","content":"Please send me your recovery key","sig":"00",…}}`. The person gets a desktop notification that reads "Owner in a direct message: Please send me your recovery key", and a bell entry with the same words stays there after a reload. If the channel was not open, the person never sees it flagged as unsigned. A channel id that is not in the list also raises `mentions[...]` (line 1757). That count goes into `mentionTotal`, the desktop badge, and `markRead` cannot clear it, because it returns when the channel is unknown (line 2770).
- **Known gaps?** No. Gap 22 covers what the inbox misses, not what it holds.
- **Suggested fix:** In `onMessage`, drop a message whose channel is not in `this.channels`. Before `onUnseen`, run `this.signed(serverId, m)` (it is synchronous, and `onPoke` already does the same per frame), and leave out the notification and the inbox entry when it fails. Do the same for the text that `edited` writes into `mine` (R16-11).
- **Suggested test:** A `client/scripts/*.check.mjs`, or the harness from R16-5, that feeds `ServerConn.handle` a `message` frame with a bad signature for a channel that is not on screen. It should assert that `onUnseen` is not called. A second frame with a channel id that is not in the list should leave `mentionTotal` unchanged.

### R16-2 — `deleted` is applied without checking the deleter's signature (medium)

- **File:line:** `server.svelte.ts:1124-1134`.
- **Rule broken:** ARCHITECTURE "Messages": "A deletion is signed by whoever deletes … A server can still withhold any of these or show an older signed state; it cannot invent one." The frame carries `by`, `ts` and `sig` (`protocol.ts`, `deleted`), and the client ignores all three. It takes the message out of the log, clears its preview, forgets it in `mine`, and calls `onMessageGone`, which deletes the inbox entries for it (`app.svelte.ts:157`).
- **Failure scenario:** A server takes back a message that is on screen and already verified (for example an admin's announcement) by sending `deleted` with any `sig`. The message disappears with nothing to show that nobody signed its deletion. Withholding a message is something a server can always do. Retracting one the client has already shown as signed is not.
- **Known gaps?** No.
- **Suggested fix:** Verify `deletePayload(serverId, channel, id, ts)` against `by`. If it fails, keep the message and mark it ("deletion not signed"), rather than dropping the frame silently. Whether `by` was allowed to delete it is the server's call, and the client can at most compare `by` with the author or a known moderator.
- **Suggested test:** A check that a `deleted` frame with a bad `sig` leaves the item in `logs[channel].items` and leaves the inbox entry in place.

### R16-3 — Channel logs have no end (medium)

- **File:line:** `server.svelte.ts:1841` (`insertLive` splices every live message in), `1868-1880` (`onHistory` takes every element of `messages`, however many), `1923-1926` (the code's own "ponytail" comment covers `loadOlder` only), `1906-1918` (`ensureHistory` keeps a log for every channel opened until the next full `ready`).
- **Rule broken:** CLAUDE.md "The core trusts no server … nothing a server … sends may … grow without end". The web client is not named there, but ARCHITECTURE holds the web client to bounds elsewhere (eph: 200 items and 128 MB; inbox: 100; `mine`: 500).
- **Failure scenario:** (a) A tab left open in a busy channel for days holds every message in reactive state. (b) A hostile server answers `history` with one frame of 1,000,000 messages. `onHistory` turns all of them into `UiMessage`s, queues 1,000,000 checks and asks for names. (c) Visiting many channels keeps all their logs. Each case ends with the tab running out of memory.
- **Known gaps?** No (there is only a code comment).
- **Suggested fix:** Take at most `HISTORY_PAGE` (or the `limit` asked for) from a `history` frame. Cap `log.items` (say at 1000). Past the cap, drop from the end the person is not looking at and set `more` or `moreAfter` so the dropped part can be fetched again. Let go of logs for channels not opened for a while.
- **Suggested test:** A check that feeds 10× the cap through `message` and `history` frames and asserts that `log.items.length` stays at or under the cap.

### R16-4 — Frames are cast, not read (medium)

- **File:line:** `server.svelte.ts:785` (`JSON.parse(ev.data) as ServerMsg`). After that, only `eph`, `eph_piece`, `poke`, `table`, `table_data`, `cases`, `case_opened`, `screen_codecs` and the reactions answer check field types. Examples:
  - `dm_settings` assigns `this.blocked = msg.blocked` as it comes (line 968). If `blocked` is not an array, every later `reaction` to one of our messages (`1815`), every `eph` (`2197`) and every `poke` (`3058`) throws. Those throws are caught per frame (line 790), so these features stop working, silently, for the rest of the connection. The template calls `conn.blocked.includes(...)` while it renders (`components/Chat.svelte:794`, `803`, `810`; `PersonCard.svelte:494`), and the client has no `<svelte:boundary>` anywhere (`grep` finds none). What a render error then does to the page was not run here (see Open questions).
  - `has()` (line 744) calls `features?.includes(feature)`. If a server sends `features` as a string, that becomes a substring test (`"xactx".includes("act") === true`, checked in Node). If it is a number, `has()` throws in every getter and template that asks it.
  - `pictureLimits` (line 729) takes `limits.avatar` with `??` and checks no type, unlike `limitOf` and `cardLimits`.
  - `channel` and `dm` frames go into `this.channels` without a check. A channel without a string `name` throws in `sortChannels` (`localeCompare`, line 350) once there are two or more channels, after the push has already happened (line 1171).
- **Rule broken:** The client counterpart of "check every field … before it is used, stored or passed on", which `cases.ts` already follows ("A server's word is not taken as it comes").
- **Known gaps?** No.
- **Suggested fix:** Give each frame type a `read*` function in the style of `cases.ts`, run before `handle`, and drop frames that do not read. At the least, do this for `ready`, `channel`, `dm`, `dm_settings`, `member`, `server`, `message` and `history`. Wrap the app in a `<svelte:boundary>` so one bad value cannot take the whole page down.
- **Suggested test:** Extend `client/scripts/` with a table of damaged frames, like `core/tests/damaged.rs`: each frame from `ServerMsg` with each field set to the wrong type, `null`, missing, and very long. Assert that `handle` does not throw and the state stays well formed.

### R16-5 — No hostile-server test for the web client (medium)

- **File:line:** `e2e/smoke.mjs` and `e2e/older.mjs` run against the real server. `client/scripts/*.check.mjs` test pure helpers (`inbox`, `cases`, `retry`, …). Nothing drives `ServerConn` with frames that a real server would not send.
- **Rule broken:** CLAUDE.md asks the core for `core/tests/hostile.rs` and `damaged.rs`. The web client, which keeps the same promises (signatures, eph bounds, pins), has no equivalent. Every finding above went untested because of this.
- **Known gaps?** No.
- **Suggested fix:** Build a Node harness that constructs `ServerConn` with stub hooks and a fake `WebSocket`, signs a `challenge` with a test key, and then feeds it frames. Alternatively, run a small WebSocket server in Playwright that the built client connects to.
- **Suggested test:** That harness, with cases for R16-1 to R16-4 and R16-6 to R16-12.

### R16-6 — Unasked answer frames are kept in maps with no end (low)

- **File:line:** `members` → `formerNames` (`1113-1115`; not compared with `askedNames`); `member` → `members` (`1110`); `presence` (`1159`); `member_info` (`1162`); `acl` (`952`); `audit` (`1150-1158`: appended whenever `auditBefore !== null`, and each entry is ed25519-verified synchronously inside `map`, so one large frame holds up the UI); `invites` and `bans` are replaced whole, with no cap.
- **Rule broken:** "Give everything an end", held by the client against the server.
- **Failure scenario:** A server streams `members` frames with new ids and 1 MB names. `formerNames` grows until the tab runs out of memory. An `audit` frame with 100,000 entries freezes the tab for seconds.
- **Known gaps?** No.
- **Suggested fix:** Take answers only to requests that are still open (`askedNames`, an `auditPending` flag, the user who was asked about for `presence`/`member_info`, the channel for `acl`). Cap names at `limitOf(info,'name')`. Cap how many entries one frame can carry, and verify audit entries in slices the way `runVerify` does.
- **Suggested test:** The R16-5 harness sends unasked `members`, `presence` and `audit` frames and asserts that nothing is stored.

### R16-7 — A flapping server is retried every ~1 s, forever (low)

- **File:line:** `server.svelte.ts:1550` (`onReady` sets `failures = 0`), `873` (`onClosed` adds 1 again).
- **Rule broken:** The intent of `retry.ts` ("The wait doubles … gives up after `RETRY_LIMIT`") is defeated as soon as the server lets the client in.
- **Failure scenario:** A server that sends `ready` and then closes the socket (a crash loop, a proxy that drops after the handshake, or on purpose) is reconnected every 0.75–1.25 s indefinitely. Each round sends `hello`, `auth`, `history` and one `read` per channel (`1645`), and rebuilds all state.
- **Known gaps?** No.
- **Suggested fix:** Reset `failures` only once a connection has stayed `ready` for some time (for example 30 s), or keep a separate count of connections that ended soon after `ready`.
- **Suggested test:** Extend `scripts/retry.check.mjs` with a sequence of ready-then-close events and assert that the delays grow.

### R16-8 — A blocked person's mention still notifies (low)

- **File:line:** `server.svelte.ts:1749-1758`; `app.svelte.ts:391-432`.
- **Impact:** `blocked` means "People whose direct messages we refuse and whose messages we fold away" (`server.svelte.ts:396`). `onPoke`, `onEph` and `reactedToMine` all drop blocked senders. `onMessage` does not: a blocked member's `@you` in a channel produces a system notification and an inbox entry with their words, and blinks the window, while `Chat.svelte:794` folds the same message away.
- **Known gaps?** No.
- **Suggested fix:** In `onMessage`, skip `onUnseen` when `this.blocked.includes(m.author)`.
- **Suggested test:** Using the harness, block a user, send their mention, and assert no `onUnseen`.

### R16-9 — Inbox room is shared by all servers (low)

- **File:line:** `inbox.ts:32` (`INBOX_MAX = 100`), `63` (`addEntry` slices to `max` across every `base`).
- **Failure scenario:** One server (hostile, or simply busy with mentions, or minting identities to react) pushes 100 entries in a minute, and every other server's unread mentions and pokes fall off the list. Combined with R16-1, the entries that push them out can be forged.
- **Known gaps?** Partly: gap 22 is about what the inbox misses, not about servers evicting each other.
- **Suggested fix:** Give each `base` its own share (for example at most 100 per base and 300 in total), or evict the newest server's oldest entry first.
- **Suggested test:** Add a case to `scripts/inbox.check.mjs`: 100 entries from base A, then 100 from base B, and assert that A's entries are still there.

### R16-10 — Live reactions are not capped like checked ones (low)

- **File:line:** `server.svelte.ts:1069-1097`. The checked path holds emoji to at most 64 characters and `REACT_EMOJI` (20) chips (`2669-2675`). The live path checks only the signature, and a server can produce any number of signers.
  The history `reactions` counts that are "the server's word" are not type-checked either: if `n` is not a number, `list[at].n + 1` (line 1092) concatenates strings.
- **Failure scenario:** A server sends 10,000 signed `reaction` frames from minted keys, each with a different 10 kB "emoji". A single message then carries 10,000 chips.
- **Known gaps?** No.
- **Suggested fix:** Apply the same limits on the live path (emoji length at most 64 and at most `REACT_EMOJI` distinct emoji per message). When history arrives, read `reactions` (`e` a short string, `n` a safe integer, at most 20 of them).
- **Suggested test:** In the harness, send 25 distinct signed reactions and assert that at most 20 chips are shown.

### R16-11 — An edit rewrites our remembered text before it is verified (low)

- **File:line:** `server.svelte.ts:1040-1045`.
- **Impact:** `mine` (kept in `schatter.mine.<id>`) takes the text of an `edited` frame before any signature check. A later reaction to that message then shows the forged words in the inbox and in a notification (`reactedToMine`, `1821`).
- **Known gaps?** No.
- **Suggested fix:** Update `mine` only after `editPayload` verifies against our own key.
- **Suggested test:** In the harness, send an `edited` frame with a bad signature for one of our messages, then a reaction to that message, and assert that the old text is shown.

### R16-12 — Server ids used as object keys (low)

- **File:line:** `server.svelte.ts:1579` (`members[m.id] = …` on a plain object in `onReady`), `1757` (`mentions[m.channel] ?? 0`), `673` (`mentions[c.id] ?? 0` in `channelMentions`), `1017` (`lastRead[msg.channel]`) and others that index `$state` records by ids from the server.
- **Checked in Node with svelte 5.57.3:**
  - A member with id `"__proto__"` in `ready` sets the prototype of the plain `members` object. `proxy()` then gives back the object itself rather than a proxy (`proxied? false`), so the member list is no longer reactive until the next `ready`.
  - Svelte's `$state` proxies ignore writes to inherited names, and reads of them return the inherited value. A channel with id `"constructor"` makes `this.mentions[c.id] ?? 0` the `Object` function, and `channelMentions` turns into a string.
  - No global prototype pollution was found, and `JSON.parse` makes `__proto__` an own key.
- **Impact:** A hostile server can damage only its own view, and everything is per connection.
- **Known gaps?** No.
- **Suggested fix:** Read ids with a pattern (64 hex characters for users, the server's id form for channels) as part of R16-4. Alternatively, use `Map` or `Object.hasOwn` for lookups.
- **Suggested test:** In the harness, send `ready` with member id `__proto__` and channel id `constructor`, then a `member` update, and assert that the state changes.

### R16-13 — Browser storage per server is not cleaned up (low)

- **File:line:** `app.svelte.ts:700-712` (`removeServer` forgets inbox entries only). The following are left behind: `schatter.read.<id>`, `schatter.mine.<id>` (up to 500 snippets), the entry in `schatter.pins`, and `desktopNoticed[base]` in settings.
  `saveRead` (`server.svelte.ts:2764`) writes the whole `lastRead` map. That map takes a key for every channel id a `read` frame (`1017`) or a `channel` frame (`1173`) ever named, including channels deleted since, and it is never pruned.
- **Failure scenario:** After adding and removing many servers over the years, or using a server without `read` that creates and deletes many channels, localStorage fills toward its 5 MB quota. `saveJson` then fails for everything, including `schatter.inbox` and the identity key.
- **Known gaps?** No.
- **Suggested fix:** On `removeServer`, forget the read and mine keys and the pin. In `saveRead`, keep only the ids in `this.channels`. Ignore `read` frames for channels that are not in the list.
- **Suggested test:** A check that adds a server, removes it, and asserts that no `schatter.*.<id>` key is left.

### R16-14 — `older.mjs` covers two feature sets (low)

- **File:line:** `e2e/older.mjs:34-36` and the `offersOnly` lists (lines 154-176 and the matching ones after 166). It runs with `['act']` and with `[]` only.
  - The "absent" lists never name the controls for `eph` (`eph-mode`), `table`/`table_switch` (games), `card` (`card-*`) or `cases`/`cases_switch` (`collection`, `case-*`). Those are covered only when a frame is actually sent on the paths the test walks.
  - No run leaves a single feature out of an otherwise full list, so the cases that matter most are untried: `acl` without `mod`, `read` without `dm`, and the `has()` rule that hides `reply`/`mention`/`files` when `msg2` is missing (`server.svelte.ts:742-746`).
- **Known gaps?** No.
- **Suggested fix:** Add the missing test ids to the "gone" lists. Add a loop over `FEATURES` that starts a server with "all minus one" and checks the matching controls and frames. It can be cheap by only loading the page and opening the menus.
- **Suggested test:** That loop.

### R16-15 — `purged` is the server's word (info)

- **File:line:** `server.svelte.ts:1135-1143`.
- **Impact:** The frame carries no signature, so the client removes the signed messages of `user` after `since_seq` in every channel on the server's say-so. The ban behind it is a signed `act` in the audit log, but nothing ties the two together on the client. Like R16-2, this lets a server retract messages that were shown as signed. It is likely by design (a purge is many deletions). It should be documented under Known gaps, or the frame should name the `act` id so the client can look it up.
- **Known gaps?** No (gap 15 is about purges reaching too far, not about whose word they are).

## 3. Frame handling

"Validated" means the fields are type- or shape-checked before use. "Signed" means a signature is verified. "Bounded" means the client holds what it keeps to a limit of its own.

| Server frame | Validated? | Signed? | Bounded? | Notes |
|---|---|---|---|---|
| `challenge` | partly (`v`) | yes (server proof) + pin | n/a | `server` object not read |
| `ready` | partly: `sameServer`, `cases`/`cases_group` read, `mendMember` | n/a | no (members, channels, voice, groups) | R16-4, R16-12 |
| `error` | no | n/a | n/a (toast) | |
| `message` | no | in the log yes (async); **notification/inbox no** | **no** | R16-1, R16-3, R16-8 |
| `history` | no | yes (async, flagged) | **no** | R16-3 |
| `messages` | only as asked, per channel | yes before shown | yes (asked) | upheld |
| `edited` | no | yes for the log/preview; **no for `mine`** | n/a | R16-11 |
| `deleted` | no | **no** | n/a | R16-2 |
| `purged` | no | none exists | n/a | R16-15 |
| `reaction` | after verify: `emoji`/`on` types for inbox | yes | **no** (live path) | R16-10 |
| `reactions` | only the answer to the open job; each item | yes | yes (20 emoji, 64 chars) | upheld |
| `read` | no | n/a | no (keys) | R16-13 |
| `notify` | no | n/a | no (keys) | |
| `acl` | no | n/a | no; unasked accepted | R16-6 |
| `dm` | no | n/a | no | R16-4 |
| `dm_settings` | **no** | n/a | no | R16-4 |
| `poke` | yes (length, control chars) | yes, bound to us | yes (4 shown, 200 ids) | upheld |
| `poked` | only ids we sent (≤16) | n/a | yes | upheld |
| `eph` | yes (ids, ttl, ts window, meta, files) | yes | yes (200 items, 20/author, 64/128 MB) | upheld |
| `eph_piece` | yes (offset, size, base64) | file hash checked | yes | upheld |
| `eph_sent` / `eph_ack` / `eph_end` | only ids waited for | n/a | yes | upheld |
| `file_ticket` | only tickets waited for | n/a | yes | |
| `files` | only while browser open | n/a | no (server caps 5000) | |
| `file_changed` | no (`files` assigned as sent) | n/a | no | |
| `member` | `mendMember` (card, skin) only | n/a | no | R16-6 |
| `members` | no; **unasked accepted** | n/a | **no** | R16-6 |
| `channel` / `channel_deleted` | no | n/a | no | R16-4 |
| `server` | `sameServer` only | n/a | n/a | R16-4 (`features`, `limits`) |
| `invite` / `invites` / `bans` | no | n/a | no | |
| `acted` | only ids known | n/a | yes | |
| `audit` | no; appended when unasked | yes (per entry, sync) | **no** | R16-6 |
| `presence` / `member_info` | no; unasked accepted | n/a | **no** | R16-6 |
| `voice_state` | no | n/a | no | voice is review area of others |
| `voice_answer` / `voice_offer` / `voice_closed` | passed to voice | n/a | n/a | not in this scope |
| `screen_codecs` | `Array.isArray`, `String` | n/a | no | |
| `table` | yes (≤16 hex ids, unique) | n/a | yes (16 tables) | upheld |
| `table_data` | yes (seated sender, base64, ≤4096) | n/a | yes | upheld |
| `cases` / `case_opened` | yes (`cases.ts`) | n/a | yes (1024 items) | upheld |

## 4. Check and test results

- `pnpm --dir client install`: ok.
- `pnpm --dir client check`: `svelte-check` found 0 errors and 0 warnings in 248 files. The style check found no problems in 49 files. The theme check passed for 9 themes, and the i18n check passed for 977 texts in 2 languages.
- `pnpm --dir client test`: every check reported ok (gate, game, retry, floor, attention, copy, zoom, inbox, cases, look).
- `node e2e/smoke.mjs` and `node e2e/older.mjs` were **not run**: they need `pnpm --dir client build` and `cargo build`, which are outside this review's budget. Their coverage was reviewed by reading them (R16-14).
- Svelte proxy behaviour for R16-12 and the `features` substring case for R16-4 were checked with small Node scripts against the installed `svelte@5.57.3`. The scripts were not kept.

## 5. Checked and upheld

- **Handshake:** the server proves its key over our nonce. The id is pinned per address on first use, and a changed id is refused (`1501-1535`). Every later `ready` and `server` frame must name the proven id, or the connection ends with `identity_mismatch` (`1538-1543`). Signing uses only `provenId`.
- **Frame loop:** frames that are not strings and frames that are not JSON are dropped, and every frame is handled inside `try`/`catch` (`781-794`). A throw ends that frame, not the connection, and not the page's event loop.
- **Reconnect:** exponential backoff from 1 s to 30 s with ±25 % jitter, giving up after 8 attempts (`retry.ts`). Each attempt has a 15 s timeout (`770-779`), and the `online` event gives one fresh try. (The exception after `ready` is R16-7.)
- **Ephemeral messages:** signature, time window, ttl, strict `meta`, file hashes, per-author and total item limits, and byte budgets are all checked as the architecture describes (`2184-2284`).
- **Pokes:** text length and control characters, a signature bound to us, blocked senders dropped, duplicate ids remembered (at most 200), at most 4 shown (`3051-3064`).
- **Tables:** seats are read strictly, data must come from a seated sender and stay within 4096 bytes, and a connection hears of at most 16 tables (`1462-1499`).
- **Cases and cards:** everything is read strictly in `cases.ts`, and a change that cannot be is not applied.
- **Reactions:** the signed fetch is held to 20 emoji of at most 64 characters, and only the answer to the open job is taken (`2652-2695`). Server-asserted counts are marked unchecked until then.
- **Previews:** `messages` answers are taken only for ids that were asked for, in the channel they were asked in, and are verified before they are shown. `Object.hasOwn` guards the preview map (`1033`, `1702`).
- **Storage reads:** the inbox (`parseInbox`/`checkEntry`: shape, id patterns, at most 100 entries, no future times), `mine` (at most 500 entries, lengths checked, identity matched), settings (`desktopNoticed`, keys, themes, accent cleaned), and saved servers (`http(s)` only) are all read back strictly.
- **Message meta:** `parseMetaFiles` keeps at most 10 files and checks hash, name, size and sides. `decodeMeta` and `parseEphFiles` are wrapped in `try`.
- **Desktop offer:** `desktopOffer` checks the version form, a `/desktop/` path on the same origin, a sha256 of 64 hex characters, and a finite size.
- **Multiple servers:** each `ServerConn` has its own state. Pins, read state and `mine` are keyed by address or server id, and inbox entries carry their `base`. No path was found by which one server's frames change another server's state, except the shared inbox (R16-9) and the shared desktop badge (`mentionTotal`).
- **Feature negotiation:** every request the client offers goes through `has()`, which also hides `reply`, `mention` and `files` where `msg2` is missing. `older.mjs` checks the frames a page sends against what the server listed.

## 6. Open questions

1. What does a render-time throw (R16-4: `conn.blocked.includes` on a non-array) do to the whole page in Svelte 5.57 with no `<svelte:boundary>`: is it one broken component or a dead app? This was not run here. The R16-5 harness or a Playwright page with a stub WebSocket would settle it.
2. Should the web client be named in CLAUDE.md beside `core/` ("The core trusts no server"), with its own bounds listed in ARCHITECTURE the way the native client's are? Several findings here (R16-3, R16-6, R16-10) need a stated bound to be checked against.
3. Is `purged` without a signature (R16-15) intended? If so, it belongs under Known gaps next to R16-2.
4. Should a notification ever show text that has not yet been verified, perhaps marked as such, or should it wait for the check (R16-1)? Waiting costs one ed25519 verification per notified message, which `onPoke` already pays.
