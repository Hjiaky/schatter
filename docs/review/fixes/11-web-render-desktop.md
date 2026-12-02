# fix-11: web rendering, markup, browser voice, the Electron shell

Branch `claude/fix-11-web-render-desktop`. Findings from `17-client-render.md`,
`23-fuzz-markup.md`, `18-voice-desktop.md`, `verify-05-call-privacy.md` (R18-1) and
`verify-07-electron.md` (R18-2, R18-9, R18-10).

Every fix has a test that fails without it; each was checked by taking the fix out again
(for voice and the desktop by a mutant per fix, listed below).

## Status per finding

| ID | Status | Commit | Test |
|---|---|---|---|
| R17-1 | fixed | `3c8585e` | `client/scripts/colour.check.mjs` (helper, and no `style:` takes `.color` unchecked); `e2e/render.mjs` step "a group colour with `;` in it draws no overlay and fetches nothing" |
| R17-2 | fixed | `91a9565` | `client/scripts/markup.check.mjs` block `// fix-11`; `e2e/render.mjs` step "a message of 1333 spoilers makes … elements" |
| R23-1 | fixed | `91a9565` | `markup.check.mjs`: shapes "marks that never close", "bold …", "spoilers …", "nested, then never closing" under 20 ms at 10 000 characters; 4× the text < 8× the time |
| R23-2 | fixed | `91a9565` | `markup.check.mjs`: "punctuation after an address", "runs of trailing punctuation" |
| R23-4 | fixed | `91a9565` | `markup.check.mjs`: "fences that never close" |
| R17-3 | fixed | `91a9565` | `markup.check.mjs` (every bidi control ends an address); `e2e/render.mjs` step "a direction control ends an address, and every link is drawn left to right on its own" |
| R23-3 | fixed (web) | `91a9565` | as R17-3 (`‮https://evil.example/…` → text `‮` + link, drawn `dir="ltr"`, `unicode-bidi: isolate`) |
| R17-4 | fixed | `91a9565` | `markup.check.mjs` (`linkLabel`); `e2e/render.mjs` step "a host in look-alike letters is shown as xn--…" |
| R23-5 | fixed (web side) | `91a9565` | `markup.check.mjs`: `http://<bidi>x` is text. Native side: fix-09 (see "Rules shared with native") |
| R23-6 | fixed (web side) | `91a9565` | `markup.check.mjs`: `ß`, `中`, `𝚈`, `_`, `9`, `١` before `http://` give no link |
| R23-7 | fixed (web side) | `91a9565` | `markup.check.mjs`: NEL is whitespace, U+FEFF is not, in addresses, marks, fences and `plainText` |
| R23-8 | fixed (web side) | `91a9565` | `markup.check.mjs`: `http://*****`, `nhttp://x*\|*` |
| R17-6 | left open (documented) | — | — |
| R17-7 | left open (Known gap 11) | — | — |
| R18-1 | fixed | `724092d` | `e2e/voice-local.mjs` steps "a microphone fetched for a device change is stopped when the call ends meanwhile" (V5 case c) and "a device change that fails leaves no second microphone on" (V5 case d) |
| R18-3 | fixed | `724092d` | `e2e/voice-local.mjs` step "a share given up while its picker was open turns the share sound off again" |
| R18-4 | fixed | `724092d` | `e2e/voice-local.mjs` steps "voice frames of the wrong type are dropped, and the call goes on" and "a stream the server names after no member gets no player" |
| R18-7 | fixed | `724092d` | `e2e/voice-local.mjs` step "a microphone that ends mid-call is fetched again, and the person is told" |
| R18-2 | fixed | `2671639` | `desktop/check.mjs --packaged`: `packaged-fuses`, `packaged-run-as-node`, `packaged-remote-debugging`, `packaged-switches` |
| R18-5 | fixed | `2671639` | `desktop/check.mjs` (`--auto`): `CHECK camera` |
| R18-6 | fixed | `2671639` | none in code (a lock bump); `check.mjs` runs on 44.11.6 |
| R18-8 | fixed | `2671639` | `desktop/check.mjs` (`--auto`): `CHECK notify-kept` |
| R18-9 | not a bug beyond gap 18 (V7) | — | — |
| R18-10 | left open, documented (V7: unreachable) | — | — |
| R18-11 | left open, documented | — | — |

Mutants killed (each fix taken out alone, the rest kept):
`refreshInput`'s `finally` → R18-1 step fails; both `watchMic` calls → R18-7 step fails;
`shareAudio(false)` in `startShare`'s `finally` → R18-3 step fails; `isSdp`/`isSlots` →
"1 rejoin(s)"; `mayHold` for voices → a player for `fff…f`; `camera()` in `permit` →
`CHECK camera FAIL`; the cap in `keepShown` → `CHECK notify-kept FAIL 1000 kept`; the
unfixed package (no fuses, old `main.js`) → all four `packaged-*` checks fail; the old
`markup.ts` → `markup.check.mjs` fails (120 ms for 9999 characters) and `e2e/render.mjs`
fails at the links step; the old components → `colour.check.mjs` and `e2e/render.mjs` fail
(swatch `position: fixed`, `background: url(http://evil.invalid/overlay.png)`).

## Notes per finding

**R17-1.** `client/src/lib/colour.ts`: `cssColour(v)` returns `v` only if it is a string
`#rrggbb`, else `undefined` (no style). Used at all five sinks (`Members.svelte`,
`UserCard.svelte`, `Dialogs.svelte`, `Soundboard.svelte` ×2). fix-10 owns
`server.svelte.ts`, where the frames are read; it can drop bad colours there with the same
helper (`import { cssColour } from './colour'`), so either side alone stops it.

**R17-2, R23-1, R23-2, R23-4.** `markup.ts` is rewritten for linear time:
- `closing()` reports "no closer at all" apart from "opens nothing"; a mark that found no
  closer is not looked for again in the same text (a later opener sees a subset of the
  same candidates).
- The trailing punctuation of an address is walked back in a loop; no `[…]+$` on member text.
- The lines that close a code block are listed once; each opening line takes the first
  after it.
- A message makes at most `MAX_PIECES = 100` formatted pieces (links, mentions, code, bold,
  italic, spoilers); past that the rest is text. In Chromium a message of 1333 spoilers
  makes 218 elements (was ~1330).
- Measured (node, 10 000 characters): `*a ` 1.8 ms (was 152), `**a ` 0.8 (106), `||a ` 0.6
  (102), nested 2.0 (143), dots 1.8 (55), fences 1.5 (28). The review-23 fuzzer
  (`fuzz-markup/ts`, 90 s, 105 582 inputs) found nothing slow; its `slow.mjs` reports
  0 shapes over 50 ms at 10 000 characters. Its one failure ("reparse changed the text", a
  `\r` before `\n` across two blocks) is an artefact of its oracle and happens with the old
  `markup.ts` too.

**R17-3, R23-3.** An address ends at any of U+061C, U+200E, U+200F, U+202A–202E,
U+2066–2069. `Rich.svelte` gives every link `dir="ltr"`, which isolates it
(`unicode-bidi: isolate`), so an override before it cannot reverse it. The server's rule is
unchanged (overrides stay allowed in messages); the review's open question 2 is answered by
the client alone.

**R17-4.** `linkLabel(url)` (in `markup.ts`, used by `Rich.svelte`): a host that is not
printable ASCII is shown as the browser goes to it (`xn--…`, from `new URL`). The most
conservative option was taken: every non-ASCII host, not only mixed-script ones (`аррӏе.com`
is all Cyrillic and would pass a mixed-script test). The tree keeps the typed text, so copy
and the native differential are unchanged. Native should do the same (fix-09).

**R17-6.** Not changed. The CSP cannot stop R17-1: Svelte sets `style:` through the CSSOM
(`style.cssText`), which `style-src` does not govern, and the beacon goes through
`img-src https: http:`, which pictures from other servers need. The CSP string lives in
`server/src/web.rs` (not this session's) and must stay equal to `desktop/main.js`
(`check.mjs` compares them). What stays: `style-src 'unsafe-inline'`, `img-src`/`media-src
https: http:`, `connect-src *`. R17-1 is closed at the sinks instead.

**R17-7.** Left as Known gap 11. "Open original" and the file links point at
`/f/…?k=<key>` on purpose: `e2e/smoke.mjs` requires it (`viewer-external` → `/f/`,
`files-download` `target=_blank`), and in the desktop app the link goes to the system
browser, which a `blob:` cannot. A blob for pictures only would change that behaviour; it
belongs with gap 11's own fix (a key per file that expires).

**R18-1.** `refreshInput`, `start` and `startTest` keep what they fetched in outer variables
and stop it in `finally`/`catch` unless it became `this.stream`/`this.mic`. After
`replaceTrack`, a call that ended meanwhile (`gen` changed or no `this.stream`) takes
nothing.

**R18-3.** `startShare` holds the capture as soon as the picker gives it; every way out
that does not make it `this.capture` stops it and, unless another share of ours (current or
parked) uses it, calls `schatterDesktop.shareAudio(false)`.

**R18-4.** In `voice.svelte.ts` (the hooks; `server.svelte.ts` is fix-10's): an offer or
answer is dropped unless `sdp` is a string of 1 B to 512 KiB (the core's `MAX_SDP`) and
`screen` is absent or `{video, audio?}` of strings up to 32 characters. A remote voice or
screen stream is kept only when its id is a 64-hex key of a member of that server, and at
most 64 of each (the server's `MAX_VOICE_MEMBERS` is 50). Membership, not the channel's voice
list, because an offer may arrive before the `voice_state` that names the newcomer.

**R18-7.** The microphone track's `ended` (unplugged, taken away) calls `refreshInput()`,
which falls back to the default device, and sets the notice `voice.mic.lost` (en, de).
`devicechange` is not listened to: a device that goes away ends its track, which is what
matters; a new default device is not switched to mid-call.

**R18-2.** As V7 proposed:
- `desktop/package.json` `build.electronFuses`: `runAsNode`,
  `enableNodeOptionsEnvironmentVariable`, `enableNodeCliInspectArguments`,
  `grantFileProtocolExtraPrivileges` false; `onlyLoadAppFromAsar`,
  `enableEmbeddedAsarIntegrityValidation` true (the latter only has effect on Windows).
  `enableCookieEncryption` left alone (the app keeps nothing in cookies; one-way).
- `main.js`: `--auto`, `--probe-lock`, `SCHATTER_CLIENT` only when `!app.isPackaged`;
  `SCHATTER_TONE` and `SCHATTER_CSP` are read only inside the `--auto` checks, so they go
  with it. A packaged app started with `--remote-debugging-port`/`-pipe` exits with 1.
- Checked on the real package (`electron-builder --linux dir`, Electron 44.11.6, under
  Xvfb): the fuses read as set, `ELECTRON_RUN_AS_NODE=1 … -e` prints nothing, the debugging
  port never answers, `SCHATTER_CLIENT=<foreign page> --auto` loads the bundled client (a
  screenshot showed the name prompt) and runs no checks, and the page still loads with the
  asar-only and file-privilege fuses.
- Windows was not built or run here.

**R18-5.** `permit` refuses `media` when the request's `mediaTypes` or the check's
`mediaType` names `video`. Not "exactly `['audio']`" as the review proposed: Electron routes
`getDisplayMedia` through the same `media` request with no device types listed, and that
must still reach the display handler.

**R18-6.** `npm install --package-lock-only electron@44.11.6`: only `electron` moved in the
lock; `package.json` now asks for `^44.11.6`. 45 is for a later change.

**R18-8.** `keepShown` keeps at most 50 notifications, oldest out; a notification with a
tag already kept replaces it and becomes the newest.

**R18-9.** Not a bug beyond gap 18 (V7): the lock needs an installed package the attacker
built, which gap 18 already covers.

**R18-10.** Not changed, as V7 concluded: no other frame or window can reach the preload
(`frame-ancestors 'none'` refuses even our own frames; `will-navigate` and
`setWindowOpenHandler` keep everything else out), and a `senderFrame === mainFrame` check
would not stop a same-origin frame, which calls the parent's bridge from the main frame.

**R18-11.** Not changed: the app shows pictures from the servers it joins, whose hosts are
not known when the CSP is written. Documented below.

## Rules shared with native (for fix-09)

The web parser now reads a message by these rules; `native/src/ui/markup.rs` should follow
them so the two clients agree (R23-5..R23-8, R23-3, R17-2):

1. **Whitespace** is Unicode `White_Space` (Rust's `char::is_whitespace`): NEL (U+0085) is,
   U+FEFF is not. Native already does this; nothing to change.
2. **A word starts** after anything but a letter or digit of any script (Rust's
   `char::is_alphanumeric`) or `_`. Native already does this in `linked`.
3. **An address** is `http://` or `https://` (ASCII, any case) up to whitespace, one of
   `` < > " ' ` ``, or one of the direction controls U+061C, U+200E, U+200F, U+202A–202E,
   U+2066–2069; minus trailing `.,;:!?)]}*|`; and only if something other than punctuation
   follows the scheme. **Native change:** add the direction controls to what ends an
   address in `url_at` and `url_span`.
4. **An address is skipped whole** before marks are looked for exactly where it is one:
   at a word start (rule 2) and by rule 3. **Native change:** `inline` checks `at_word`
   before `url_span` (today it skips an address in the middle of a word).
5. **At most 100 formatted pieces** per message (link, mention, code, bold, italic,
   spoiler, counted in document order, the outer mark before its inside, across all
   blocks); past that no piece is made and the rest is text. **Native change:** a budget
   through `inline`, `linked` and `parse` (code blocks do not count).
6. **Linear time:** a mark that found no closer is not looked for again in the same text;
   fences take the first closing line from a list made once. **Native change** (R23-1,
   R23-4 are both clients').
7. **Links are shown** isolated left to right (native: U+2066 … U+2069 around the link's
   run), with a non-ASCII host as `xn--…`.

What still differs: the web makes a link only of what the browser's URL parser takes
(`http://[`, a host IDNA refuses), so for those native shows a link and the web text. Both
skip the address whole, so marks agree; opening re-checks on both sides.

## Protocol

No protocol change. Nothing other implementations can see: the client takes less from a
server (colours, voice frames, remote streams), never asks for more.

## Gaps left open (proposed Known-gaps wording)

- **Gap 11, add:** "The browser opens a file's address, key and all, in a tab (Open
  original, a file's link): it then sits in the browser's history and, in the desktop app,
  the system browser's."
- **New, or a line in "Security notes":** "A link is shown with its typed text, apart from a
  non-ASCII host, which is shown as `xn--…`. An address with a user name in it
  (`https://bank.example@evil.example/`) is shown as typed; where it goes is the host
  after the `@`."

## Doc changes needed

1. `docs/ARCHITECTURE.md`, after "Formatting (bold, italic, code, quotes, spoilers) is a
   matter of display only: the client parses the text into a tree and renders elements,
   never HTML." add:
   > Anyone can write a message, so its parse is linear in its length, and one message
   > makes at most 100 formatted pieces (links, mentions, code, bold, italic, spoilers);
   > the rest is text. Both clients read it by the same rules: whitespace is Unicode's
   > White_Space; an address starts at a word start, ends at whitespace, `<>"'\``` or a
   > direction control, and drops trailing punctuation; it is taken whole before marks.
   > A link is drawn left to right apart from the text around it, so a direction
   > override cannot turn it around, and a host that is not plain ASCII is shown as the
   > browser goes to it (`xn--…`). Colours a server gives (groups, sounds) are used only
   > as `#rrggbb`.
2. `docs/ARCHITECTURE.md` → "Desktop shell", after "…full screen and clipboard-write
   permissions." add:
   > The microphone permission is never a camera. The packaged app is built with Electron's
   > fuses set: it cannot run as Node, takes no `NODE_OPTIONS` or `--inspect`, loads only
   > from its asar (checked on Windows), and refuses to start with remote debugging. The
   > switches the checks use (`--auto`, `SCHATTER_CLIENT`, `SCHATTER_TONE`,
   > `SCHATTER_CSP`) count only in a development run. Pictures and media come from any
   > http(s) host, as in the browser: each one tells its host the user's address. IPC
   > handlers do not look at the sender: only the app's one main frame has the preload,
   > and `frame-ancestors 'none'` keeps even our own pages out of frames.
3. `docs/ARCHITECTURE.md` → "Voice", after "Loss concealment, …": add
   > The client takes from a server only what a call can be: an offer or answer is a string
   > of at most 512 KiB, a remote stream is a member of that server, at most 64 of them. A
   > microphone that goes away mid-call is fetched again (the default one) and the person
   > told; every microphone or capture fetched and not used is stopped.
4. `docs/ARCHITECTURE.md` → Known gaps: gap 11 as above; gap 18 needs no change (R18-9).
5. `docs/testing.md`, the list of automated tests: add `colour.check.mjs` (colours a server
   gives go into styles only as `#rrggbb`) to the `client/scripts` list (which says "the
   five checks"; there are more now), and
   > `node e2e/render.mjs` (what a hostile server's colours, links and marks can make the
   > page draw) and `node e2e/voice-local.mjs` (microphones and share sound stopped when a
   > call no longer uses them; voice frames of the wrong type; streams named after no
   > member), with the same needs as `smoke.mjs`,
   and for the desktop: `npx electron-builder --linux dir && node desktop/check.mjs
   --packaged` (fuses and refused switches on the packaged app).
6. `CLAUDE.md` → Checks: add `node e2e/render.mjs` and `node e2e/voice-local.mjs` after
   `node e2e/older.mjs`.

## Check results (this container, 2026-12-01)

- `pnpm --dir client check`: pass (0 errors, 0 warnings; style, theme, i18n ok).
- `pnpm --dir client test`: every script prints ok, `colour.check.mjs` included.
  `retry.check.mjs` prints "retry: ok" but its process does not exit (Vite stays open) until
  it is killed. The same happens with main's client sources, so it predates this branch.
- `node e2e/render.mjs`: 5/5. `node e2e/voice-local.mjs`: 7/7.
- `node e2e/smoke.mjs`: **fails** after "a channel restricted to a group disappears for
  everyone else" (waits for `member-<id>`). `node e2e/older.mjs`: **fails** after "a message
  offers no reply…" (same wait). older.mjs fails the same way with main's client
  (`0c66423`), so this predates this branch. The smoke steps before the failure, including
  markup, links and colours, passed.
- `desktop`: `node check.mjs` under Xvfb with `--no-sandbox` (root): all 23 CHECK lines ok,
  `camera` and `notify-kept` included. With `CI=1` (`--ozone-platform=headless`) Electron
  stops at GTK ("Can't create a GtkStyleContext without a display connection") in this
  container, before any check runs; this is not a change of this branch.
  `node check.mjs --packaged` after `npx electron-builder --linux dir`: 4/4 ok.
- No Rust, `core/`, `proto/` or `native/` file was changed, so cargo and the native checks
  were not run.
