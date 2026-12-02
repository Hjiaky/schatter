# Review 15: native UI and hostile content — gap report

Reviewed at `main` (detached), 2026-12-01. Read-only review. No code was changed.

## 1. Scope

- `native/src/ui.rs` and `native/src/ui/*` (chat, rich, markup, dialogs, members, sidebar,
  settings, soundboard, emoji, parts, icons, rail, screens), plus `native/src/fetch.rs` where
  the UI asks it for pictures.
- `native/tests/{look,screens,e2e}.rs`, and the unit tests in `ui/markup.rs`, `ui/chat.rs`
  and `ui.rs`.
- Rune at the pinned commit `2f15e4a` (`crates/rune/src/open_url.rs`, `a11y/node.rs`,
  `el/help.rs`). I read it to see what `Tx::open_url` and `.help()` actually do.
- I compared against `docs/ARCHITECTURE.md` ("The native client", Known gaps),
  `docs/design/everyday-completeness.md` and the web client (`client/src`).

Method: I read the code and measured cost where it mattered. A scratch crate pulled in
`ui/markup.rs` unchanged through `#[path]` and timed `markup::parse` (release build,
this container). I also timed the member sort. No finding below rests on guessing. Where I
could not confirm something, it is listed under Open questions.

## 2. Findings

| ID | Sev. | Where | In short |
|---|---|---|---|
| R15-1 | high | `ui.rs:409`, `ui.rs:1949-1966`, `ui/chat.rs:656-672`, `ui/members.rs:91` | The picture cache counts pictures, not bytes. Every picture in the log or member list is asked for on each rebuild or view. Past 400 the cache thrashes, keeping up to ~1.5 GB and fetching without end |
| R15-2 | medium | `ui/chat.rs:876-896`, `ui/chat.rs:966-982`, `ui/chat.rs:1026-1029` | Mentions are matched by display name when sent, and the id that was picked is thrown away. A namesake with a lower id gets the ping |
| R15-3 | medium | `ui/markup.rs:117-135`, `ui/chat.rs:576`, `ui/chat.rs:2054`, `ui.rs:1897-1918` | Parsing is quadratic in marks that never close, and every message is parsed again on every rebuild (once a second while an ephemeral message is in view). A member can freeze the window |
| R15-4 | medium | `ui/parts.rs:98-109` | Icon-only buttons have no accessible name. `.help()` only becomes a description |
| R15-5 | low | `ui/chat.rs:498-505` | Finding the quoted message is a linear scan for each message, so O(n²) per rebuild |
| R15-6 | low | `ui/members.rs:53-58` | The member list takes the first 20,000 members by id, not by who is online, and sorts with an allocation per comparison on every view |
| R15-7 | low | `ui/chat.rs:2035-2070` | Ephemeral messages are always shown in full, with no "show more" |
| R15-8 | low | `ui/rich.rs:224-227`, `ui/markup.rs:50-52` | Some addresses are drawn as links that Rune then refuses (`{ } | ^ \`), and the click silently does nothing |
| R15-9 | low | `ui.rs:1955`, `net.rs:1660-1664`, `ui/dialogs.rs:2844-2846` | A picture that failed stays failed until it is evicted, and the picture viewer shows "Loading…" forever |
| R15-10 | low | `ui/dialogs.rs:1696`, `ui/dialogs.rs:1838`, `ui/soundboard.rs:127,157`, `core/src/state.rs:149` | Some names a server sends are drawn without `cut` (hostile server only) |
| R15-11 | info | `ui/rich.rs:224-227`, `ui/markup.rs:41-60` | Link text can still mislead (userinfo, IDN, bidi in the path). One click opens it, with no confirmation (same as the web client) |
| R15-12 | info | `docs/ARCHITECTURE.md` Known gap 20 | The gap is out of date: the native client now shows and sends pokes |

### R15-1 — The picture cache is bounded by count only, and thrashes once more than 400 pictures are wanted (high)

- **Where:** `native/src/ui.rs:409` (`MAX_PICTURES = 400`), `ui.rs:1949-1966` (`picture()`:
  LRU eviction, the `Loading` slot inserted and `Cmd::Fetch` sent), `ui/chat.rs:656-672`
  (`make_rows` calls `self.picture(Wanted::Thumb{..})` for **every** file of **every** message
  in the log, up to 2000 messages × 20 files, `chat.rs:2463`), `ui/members.rs:91`
  (`self.face(..)` for up to 500 online plus 500 offline members on every view),
  `fetch.rs:51-57` (thumbs are decoded to 960 px a side, originals to 4096 px).
- **Rule / impact:** `CLAUDE.md`: what arrives from a server "starts no more threads, queues
  or pictures than docs/ARCHITECTURE.md names". The doc says "the window keeps 400 at most" and
  "made no larger than it is drawn". The count holds, but the memory does not, and the cache
  stops working as a cache:
  1. **Memory.** A thumbnail is kept as RGBA up to 960×960 (3.7 MB), though it is drawn at
     most 400×300 (`rich.rs:436-441`). 400 of them is about 1.47 GB. An original kept after
     the viewer closes is up to 4096² × 4 = 64 MB. Twenty originals viewed one after another
     stay in the 400-slot cache, about 1.3 GB.
  2. **Thrash.** The cache is LRU and every rebuild walks all pictures in order. When more
     than 400 distinct pictures are wanted, every one is evicted before it is asked for again,
     so nothing is ever found. Every rebuild sends a `Cmd::Fetch` for each picture. Pictures
     that do arrive are dropped because their slot is gone (`ui.rs:1147`). Downloads and
     decodes (up to 4 MB and 256 MB of decoding each) go on for as long as the channel or the
     member list is open.
- **Failure scenario:** A member posts 21 messages, each with 20 attachments whose
  client-supplied thumbnails are tiny 960×960 single-colour PNGs (a few kB each, well within
  `--upload-daily-mb`). Every native client that opens the channel decodes and keeps 400 ×
  3.7 MB. It then fetches and decodes thumbnails again on every rebuild. Rebuilds come with
  each frame in the channel, and every second while an ephemeral message is in view
  (`ui.rs:1897-1918`). The same happens without any attacker on a server with more than 400
  members who have pictures, while the member list is open: during a call it is redrawn every
  200 ms (`net.rs:1042`, levels).
- **Known gaps?** no.
- **Suggested fix:** Ask only for pictures in rows that are on screen, or within a screen of
  it. Give the cache a byte budget (say 256 MB) as well as a count. Keep a thumbnail at the
  size it is drawn × scale (≤ 800 px). Never evict pictures wanted in the same pass. When more
  are wanted than fit, leave the extra ones as placeholders instead of evicting.
- **Suggested test:** A unit test on `Client::picture` that asks for 401 distinct `Wanted`
  values twice. It asserts that the second pass sends at most a bounded number of new
  `Cmd::Fetch`, not 401. A test that a decoded thumbnail is never wider than the drawn box ×
  2. In `e2e.rs`, a bot posts 21 × 20 picture files, and the test asserts the program's
  `TRACE` fetch count stays flat over 10 s and its RSS stays under a limit.

### R15-2 — Mentions are resolved by display name, so namesakes can take each other's pings (medium)

- **Where:** `ui/chat.rs:876-896` (`resolve_mentions`), `ui/chat.rs:966-982`
  (`mention_pick`), `ui/chat.rs:1026-1029` (editing turns tokens back into `@Name`),
  `ui/chat.rs:1790-1810` (the picker list).
- **Rule / impact:** Names are not unique: the server accepts duplicates (no uniqueness check
  in `server/src/ws.rs` `clean_name`). The design asks for a picker showing "name, then id
  prefix to tell namesakes apart" (everyday-completeness §5.2). The web client keeps the id
  of what was picked (`client/src/components/Chat.svelte:249-264`). The native picker shows
  only `@name`, and `mention_pick` keeps only the name; the id in `candidates` is never used.
  When the message is sent, every `@Name` in the text is replaced by the token of the *first*
  member with that name. `state.members` is a `BTreeMap` by id and the sort by length is
  stable, so the member with the lowest id wins. Text typed as `@Name` without the picker is
  also turned into a ping, and the web client does not do that. Only 5000 names are tried,
  so on larger servers some mentions resolve to nothing.
- **Failure scenario:** Mallory sets their name to "Alice". With a freshly made key there is
  a 50 % chance their id sorts before the real Alice's, and grinding a few keys makes it
  certain. From then on, every native user who picks or types `@Alice` pings Mallory, not
  Alice, and Alice never hears of it. Editing an older message that pinged the real Alice
  re-resolves the name on save and moves the ping to Mallory.
- **Known gaps?** no. Gap 16 is about what names may be made of, not about resolving them.
- **Suggested fix:** Do as the web client does. Keep the `(label, id)` pairs picked (and those
  recovered when editing) and replace only those. In the picker, show `cut_id` or `·`-split
  key prefix next to namesakes.
- **Suggested test:** A unit test with two members named "Alice". Pick the one with the
  larger id, send, and assert that `Cmd::Say` carries `<@larger_id>`. Assert that a typed
  `@Alice` that was not picked stays plain text.

### R15-3 — Parsing is quadratic and redone for every message on every rebuild, so a member can freeze the window (medium)

- **Where:** `ui/markup.rs:117-135` (`closing` scans to the end of the text for each opening
  mark that never closes); `ui/chat.rs:576` and `ui/chat.rs:2054` (`markup::parse` for every
  message and ephemeral message, every time `make_rows` runs); `ui.rs:1897-1918` (`second()`
  rebuilds once a second while the channel shows any ephemeral message);
  `ui.rs:1189,1204,1224` (a rebuild for every ephemeral file piece).
- **Rule / impact:** The module doc says the parse "is linear in the text"
  (`markup.rs:6-8`). It is not. Measured on this container (release):

  | Input | Chars | `parse` |
  |---|---|---|
  | `"abc "` × 300 | 1,200 | 15 µs |
  | `"*a "` × 400 | 1,200 | 1.4–2.0 ms |
  | `"\|\|a "` × 300 | 1,200 | 1.1 ms |
  | `"*a "` × 1333 | 4,000 | 22.7 ms |
  | `"**a "` × 1000 | 4,000 | 18.7 ms |

  A message is cut to 1,200 characters or 16 lines unless expanded (`chat.rs:177-178`). An
  ephemeral message is not cut (R15-7), and neither is an expanded one, nor the
  notification preview (`ui.rs:1415`).
- **Failure scenario:** A member sends messages of `*a *a *a …` at the message budget (2 a
  second, `server/src/budget.rs:135`). After 100 s the channel holds 200 of them: about
  0.3–0.4 s per rebuild for every native viewer, and a rebuild comes with every new message.
  At the log's end (2000 messages) it is about 3–4 s per rebuild. If anyone also sends an
  ephemeral message, the window rebuilds every second and never answers again. A few
  ephemeral messages of 4000 characters (23 ms each, up to 200 kept, `ui.rs:114`) do the same
  faster.
- **Known gaps?** no.
- **Suggested fix:** Parse once per message id and content (keep the `Vec<Block>` in a cache
  next to the log, or in `MsgRow` reused by id). Make `closing` linear: remember, per mark,
  the last place it was looked for and found nothing, and do not look again from an earlier
  start. The web client's `closing` has the same shape but renders each message once. Do not
  rebuild every row just to count down an ephemeral message: redraw only that row.
- **Suggested test:** Tighten `anything_a_server_sends_is_read` (`markup.rs:378-401`). It
  allows 5 s today, and its 60,000-character input is cut to 10,000 before parsing. Assert
  that `parse("*a ".repeat(3333))` takes under 2 ms, or count steps instead of time. Add a
  test that builds `make_rows` for 2000 messages of 1,200 characters of open marks and asserts
  it stays under, say, 50 ms.

### R15-4 — Icon-only buttons have no accessible name (medium)

- **Where:** `ui/parts.rs:98-109` (`icon_btn_c`: `role("button")`, `focusable`, an icon
  child, no `.label`). There are 43 uses of `icon_btn`/`icon_btn_c`. The whole UI has five
  `.label(` calls (`game.rs:353,486`, `settings.rs:777,897,963`).
- **Rule / impact:** Rune names an element from `.label`, or from `labelled_by`, or from its
  text (`rune/src/a11y/node.rs:280-291`). `.help()` only becomes the *description*
  (`node.rs:296-301`, `el/help.rs:17-21`). A screen reader therefore announces mute,
  deafen, hang up, the soundboard, download, remove attachment, stop replying or editing, and
  delete group as "button", with no name. Several have no `.help` at all (`chat.rs:1664`,
  `1696`, `1740`, `1779`; `dialogs.rs:1913`).
- **Known gaps?** no.
- **Suggested fix:** Give `icon_btn`/`icon_btn_c` a required `label` argument and set
  `.label(..)` from the same words as the help.
- **Suggested test:** A test that builds the window (headless Rune) and walks
  `Runtime::elements` / the accessibility tree. It asserts that every node with role
  `button` has a non-empty label.

### R15-5 — Quote lookup is O(n²) per rebuild (low)

- **Where:** `ui/chat.rs:498-505`: for each message with `meta.re`, a linear `find` over
  `log.messages`. Also `chat.rs:561-566`, which filters `self.revealed` for every message.
- **Impact:** Up to 2000 × 2000 id comparisons on every rebuild. This adds to R15-3.
- **Known gaps?** no.
- **Fix:** Build a `HashMap<&str, &Message>` of the log once per `make_rows`.
- **Test:** A row-building benchmark or a unit test with 2000 replying messages (as in R15-3).

### R15-6 — The member list takes the first 20,000 by id and sorts on every view (low)

- **Where:** `ui/members.rs:53-58`: `state.members.values().take(20_000)` (a `BTreeMap` by
  id), then `sort_by` with `to_lowercase()` on both sides of every comparison. This runs in
  the view, so at least every 200 ms during a call.
- **Impact:** On a server with more than 20,000 members (core allows 200,000,
  `core/src/state.rs:26`), online members whose ids sort late are never listed. The sort took
  17 ms here for 20,000 names. Composer mention search (`chat.rs:922-935`) lowercases every
  member's name on each keystroke. That took ~10 ms at 200,000, which is acceptable.
- **Known gaps?** no. It is near gap 6, which is about the server.
- **Fix:** Pick online members first, and use `sort_by_cached_key`. Better, keep the sorted
  list and redo it only when members change.
- **Test:** A unit test with 20,001 members where the last by id is online, asserting it is
  listed.

### R15-7 — Ephemeral messages are always shown in full (low)

- **Where:** `ui/chat.rs:2035-2070`: `cut(&e.content, MAX_TEXT)` (10,000 characters), then
  parsed and shown whole, with `long: false`.
- **Impact:** One ephemeral message can hold 4000 characters from an honest server, or
  10,000 from a hostile one. It fills the screen with no "show more", unlike an ordinary
  message (`chat.rs:544-555`), and adds to R15-3.
- **Known gaps?** no.
- **Fix:** Apply the same `LONG_CHARS`/`LONG_LINES` cut and toggle.
- **Test:** A unit test on `eph_row` with 100 lines, asserting that `blocks` holds at most 16
  lines.

### R15-8 — Some links are drawn but cannot be opened, and nothing says so (low)

- **Where:** `ui/markup.rs:50-52` ends an address only at whitespace or `< > " ' ``. Rune's
  `check_link` also refuses `\ ^ { | }` (`rune/src/open_url.rs:155-158`). `ui/rich.rs:224-227`
  ignores the error (`let _ = tx.open_url(url)`).
- **Impact:** `https://example.org/{id}` or `https://x.org/a|b` is underlined as a link, and
  a click does nothing, with no notice and no way to copy it except by selecting the text.
- **Known gaps?** no.
- **Fix:** Stop the address at the characters Rune refuses, or use `open_url_then` and show
  the error with a "copy link" notice.
- **Test:** A unit test that every `Inline::Link` that `parse_inline` produces passes
  `rune::open_url::check`, or that a refused one gives a notice.

### R15-9 — Failed pictures stay failed, and the viewer shows "Loading…" forever (low)

- **Where:** `ui.rs:1955` (`Pic::Missing` gives `None`, the same as `Loading`, and is never
  asked for again until evicted). `net.rs:1660-1664`: when the fetch queue is full, the
  picture is marked `Missing`. `ui/dialogs.rs:2844-2846`: the picture viewer shows
  `chat.loading` for `None`.
- **Impact:** After a burst (a busy channel, R15-1), avatars and thumbnails stay blank for
  the rest of the session. An original that failed its hash check or decoding shows
  "Loading…" indefinitely.
- **Known gaps?** no.
- **Fix:** Treat a queue-full refusal as "try again later" (drop the slot rather than mark it
  `Missing`). Give the viewer a "could not be shown" state and a download button.
- **Test:** A unit test where `Update::Picture{picture: None}` for a queue refusal leaves
  the picture fetchable again. A dialog test that shows an error text for `Pic::Missing`.

### R15-10 — Some names a server sends are drawn without `cut` (low, hostile server only)

- **Where:** `ui/dialogs.rs:1696` and `ui/dialogs.rs:1703` (the ban's `by` name),
  `ui/dialogs.rs:1838` (the audit actor), `ui/dialogs.rs:1797` (an invite's creator),
  `ui/soundboard.rs:127,157,332,352` (sound names). `core/src/state.rs:149` (`name_of`)
  returns member names at whatever length the server sent, bounded only by the 16 MB frame
  (`core/src/session.rs:121`).
- **Rule / impact:** `CLAUDE.md` holds `native/` to "nothing a server sends may … grow
  without end". Most places `cut` a name to 32 or 64 characters. These do not, so a hostile
  server can make the window lay out megabytes of text in the audit log or soundboard. An
  honest server holds names to 32 characters.
- **Known gaps?** no.
- **Fix:** Have `name_of` (or a UI wrapper) return `cut(.., 64)` everywhere, and cut sound
  names.
- **Test:** In `core/tests/hostile.rs` or a UI unit test, a member and a sound with a
  100,000-character name, asserting every string the UI builds from them stays ≤ 64
  characters.

### R15-11 — Link text can still mislead, and one click opens the browser (info)

- **Where:** `ui/rich.rs:224-227`, `ui/markup.rs:41-60`, Rune `open_url.rs:206-233`.
- **What holds:** Only `http`/`https` are made links, and Rune refuses every other scheme,
  whitespace and control characters. There is no `[text](url)`: what is shown is the address.
- **What does not:** `https://bank.example@evil.example/` (userinfo is allowed), IDN hosts
  shown in Unicode (`https://аpple.com` with a Cyrillic а), and U+202E inside the path (it is
  not a control character, so neither markup nor Rune refuse it). All of these are shown as
  typed and open on one click. The web client is the same.
- **Known gaps?** no.
- **Suggested fix (optional):** Underline only the host part in a distinct style. Show the
  punycode host on hover (`.help`). Refuse to make a link of an address with userinfo or a
  bidi control.
- **Suggested test:** A markup unit test with `https://a@b.example` and `https://x.org/‮abc`.

### R15-12 — Known gap 20 is out of date (info)

- **Where:** `docs/ARCHITECTURE.md` gap 20 says "The native client receives pokes … but does
  not show them or send any yet". It does both: `ui.rs:264-280` (`take_poke`),
  `ui/members.rs:333` and `593` (sending, `Cmd::Poke`), `ui/members.rs:600-660` (shown), and
  "4 pokes shown for a server" in "The native client".
- **Fix:** Update gap 20 to say only what is left (pokes not bound to a time).

## 3. Feature parity gaps vs the web client

These are visible to the user. Each was checked in both trees.

1. **No inline audio or video players.** The web client has `<video controls preload="none">`
   and `<audio …>` (`client/src/components/Attachments.svelte:77-79`), as §6.7 asks. Native
   shows only a tile with a download button (`native/src/ui/rich.rs:480-526`).
2. **The picture viewer has no zoom, pan or next/previous.** The web client's `Lightbox.svelte`
   has zoom, pan and stepping through a message's pictures (§6.7: "a viewer with zoom and
   *open original*"). Native's `picture_view` (`ui/dialogs.rs:2822-2849`) shows a fixed-size
   picture with no zoom, no download and no next/previous.
3. **No pasting files into the composer.** The web client has `onPaste`
   (`Chat.svelte:570-574`); native has no paste handler for files (drag and drop and the
   paperclip do exist).
4. **The mention picker cannot tell namesakes apart** (§5.2). See R15-2.
5. **No writing in voice channels (`voice_text`).** Known gap 23.
6. **No cards, cases or collection** (`CaseOpening`, `Collection`, `GiftCases`, `SkinBand`).
   Known gap 24.
7. **No changelog.** The web client's `Changelog.svelte` (from settings) has no native
   counterpart; `changelog` does not appear in `native/src`.
8. **No role mark next to an author's name in chat.** Neither client has one, so
   impersonating a moderator by name rests on the short key in the member card only
   (`members.rs:225`, web `PersonCard.svelte:333`). It is listed for completeness, not as a
   native gap.

Present in native and checked: the moderation tabs Bans, Invites and Audit (the same three
as the web client); the timed-out banner (`chat.rs:1328`); DMs, block and notification
levels; the inbox (`Dialog::Notifications`); the files browser (`Dialog::Files`); ephemeral
messages; pokes; spoilers for text and pictures; the window title `(n) Schatter` and the tray
mark (`ui.rs:2369-2388`).

## 4. Missing tests

- The UI has no test with hostile content. `native/tests/look.rs`, `screens.rs` and
  `e2e.rs` post only ordinary messages. Missing:
  - 2000 messages of open marks (R15-3), with a time budget on `make_rows`;
  - more than 400 distinct thumbnails or avatars (R15-1);
  - two members with the same name and a mention picked (R15-2);
  - a member, channel and sound named with 100 k characters from a test server (R15-10).
- `markup.rs:378-401` (`anything_a_server_sends_is_read`) allows 5 seconds, and its long
  inputs are cut to 10,000 characters before parsing. It hides the quadratic cost (R15-3).
- No accessibility test checks that buttons have names (R15-4).
- No test checks that each `Inline::Link` can actually be opened by Rune (R15-8).
- No test covers `Client::picture` eviction or the `Missing` state (R15-1, R15-9).

## 5. Checked and upheld

- **No byte-indexing panics on server text.** `cut` (`ui.rs:2279`) cuts at `char_indices`.
  `markup.rs` uses `get(..)`, keeps to char boundaries, and its tests try every boundary.
  The composer slices with `get(..focus)` (`chat.rs:904`). `parts::cap` cuts at a char
  boundary. `split_code` and `rich::marked` index only after `find` on ASCII. `cut_id` and
  `initials` are char-based.
- **Markup cannot inject anything.** It produces runs and spans only, nests at most 8 deep
  (`MAX_DEPTH`), reads at most 10,000 characters (`MAX_TEXT`), and turns no more than 50
  mentions into names per message (`chat.rs:535-541`).
- **Link schemes.** Markup makes links of `http(s)://` only. Rune refuses other schemes,
  empty links, whitespace, control characters and bad authorities before opening, and passes
  the URL to `xdg-open` as a single argument with a scheme prefix, so it cannot be read as an
  option (`open_url.rs:152-187,337-338`).
- **Names.** The server refuses direction overrides, zero-width characters and blank
  fillers in names, and refuses deceptive characters in file names, topics and reasons
  (`server/src/ws.rs:3690-3725`). Native cuts names to 32 or 64 characters in chat, the member
  list, voice and the sidebar. Member cards show a short key to tell namesakes apart
  (`members.rs:225`).
- **Pictures** are decoded off the window's thread, with limits of 8192 px and 256 MB
  (`fetch.rs:187-215`). At most four are fetched at once and 256 wait. Thumbnails and
  originals must match the hash their message signed (`fetch.rs:164-170`). Downloads are
  capped at 2, 4 or 64 MB.
- **Files.** At most 20 files per message. Hashes are checked as hex, names cut to 120,
  mime types to 100 (`chat.rs:2457-2480`). Reactions are capped at `MAX_REACTIONS`, each
  emoji at 16 characters.
- **Spoilers.** Covered text is drawn transparent and is `uncopied`. A covered picture is
  not drawn until clicked.
- **Blocked people.** Their messages are collapsed. Their ephemeral messages
  (`ui.rs:1459`) and pokes (`ui.rs:269`) are dropped, and they are not notified about.
- **Notifications** are cut to 200 and 400 characters before D-Bus (`desktop.rs:61-62`).
- **Lists are bounded.** At most 500 members per section, 100 voices, 64 sounds, 200
  ephemeral messages, 2000 previews, 50 names asked for at once.

## 6. Open questions

1. **Does a picture show in chat as soon as it arrives?** `Update::Picture` (`ui.rs:1141-1150`)
   fills the cache but does not call `rebuild()`. The `face` and `files[].picture` of a row are
   set only in `make_rows` (`chat.rs:656-672`). It looks as if thumbnails and faces in chat
   appear only at the next rebuild. Where a channel sees no other change, that may be a long
   wait. I did not run the window to confirm.
2. **Combining-character floods.** Gap 16 lets names hold stacked combining marks, and
   message text may hold thousands of them. I could not confirm whether Rune or parley clips
   a glyph cluster to its line box, or how much shaping one cluster of 4000 marks costs.
3. **Duplicate message ids from a hostile server.** Element keys are built from message ids
   (`p-{id}-{i}`, `pic-{id}-{i}`, `copy-{id}-{i}`). What Rune does with two elements that
   share a key (ignore, mix up focus or selection, or assert) was not checked.
4. **Thumbnail size.** Should thumbnails be decoded at 960 px (`fetch.rs:54`) when the doc
   says a picture is "made no larger than it is drawn" and the box is at most 400×300?
