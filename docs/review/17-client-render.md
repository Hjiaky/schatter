# Review 17: web client rendering of untrusted content

Reviewer area 17 of 20. This is a review only: no code was changed. Every
finding below was reproduced. Line numbers are those of `main` at the time of
the review.

## 1. Scope

- `client/src/components/*`, read for every dynamic sink: Chat, Rich,
  Attachments, Lightbox, PersonCard, UserCard, Sidebar, Members, FileBrowser,
  Collection, Soundboard, Dialogs, SettingsDialog, SkinBand, CaseOpening,
  Changelog, T, Inbox, Pokes, Ephemeral, ServerRail, App.svelte.
- `client/src/lib/{markup,unbox,skin,themes,look,copy,util,i18n.svelte,zoom,cases,protocol,files}.ts`,
  plus the URL builders in `server.svelte.ts` and `app.svelte.ts`.
- `client/index.html`, `client/public/theme.js`, `client/src/specimen` (a dev
  build only: `main.ts:14`).
- The CSP and headers in `server/src/web.rs`, and the copy in `desktop/main.js:183`.
- Threat model. Three sources of hostile content:
  (a) a member of an honest server, held back by the server's checks;
  (b) a **hostile server**, which reaches the web client served by *another*
  server (the client is multi-server, `connect-src *`) and the desktop app,
  which loads no code from servers and so must survive the data of every
  server it joins;
  (c) the network (out of scope: TLS).

How it was checked: `grep` for `{@html}`, `innerHTML`, `href=`/`src=`/`style`,
`style:`, `setProperty`, `target="_blank"`, `window.open`, `url(`. Payloads
were run in Chromium through Playwright against `Rich.svelte` and a minimal
`style:` component, both mounted on a throwaway Vite page (since deleted). The
cost of the parser was timed with `tsx`.

## 2. Findings

| ID | Severity | Where | Summary | Known gaps? |
|----|----------|-------|---------|-------------|
| R17-1 | medium | `Members.svelte:74`, `UserCard.svelte:73`, `Dialogs.svelte:410`, `Soundboard.svelte:175,223`; source `server.svelte.ts:1586-1587` | A server's group or sound colour goes unchecked into `style:`. Svelte 5 joins it into `cssText`, so `;` injects declarations: a full-window overlay and a remote fetch | no |
| R17-2 | low | `markup.ts:47-55`, `Rich.svelte:22-44`, `Chat.svelte:752` | Hostile markup costs a lot to render: 50 messages of 4000 characters take 1.1–1.7 s of main thread and up to 67 000 DOM nodes. Benign text takes 40 ms | no |
| R17-3 | low | `markup.ts:15` (`URL_RE`), `Rich.svelte:22`; server `ws.rs:3411` (`check_content`) | Bidi overrides are allowed in message text and are taken into links. `…/report‮fdp.exe` displays as `…/report…exe.pdf` | no |
| R17-4 | low | `markup.ts:32`, `Rich.svelte:22-25` | IDN homographs: a link's text is the raw Unicode host, so `https://аррӏе.com/login` displays as `apple.com` | no |
| R17-5 | low | `server.svelte.ts:1579-1587`, `cases.ts:115` (`mendMember`) | The client takes the names, groups and sounds a server lists without the server's own form checks (`is_invisible`, length), so a hostile server's data is trusted for display | partly 16 |
| R17-6 | info | `web.rs:34`, `desktop/main.js:183` | The CSP stops script injection, but not CSS injection (`style-src 'unsafe-inline'`) or beacons (`img-src https: http:`). Both are needed today, and together they are what makes R17-1 matter | no |
| R17-7 | info | `Attachments.svelte:39`, `Lightbox.svelte:281` | "Open original" opens `/f/…?k=<download key>` in a tab, so the key lands in browser history | 11 |

### R17-1: CSS declaration injection through a server's colours (medium)

- **Where:** `client/src/components/Members.svelte:74`,
  `UserCard.svelte:73`, `Dialogs.svelte:410` (`style:background={g.color}`),
  `Soundboard.svelte:175` and `:223` (`style:--c={s.color}`). The data comes
  from `server.svelte.ts:1586` (`this.groups = msg.groups ?? []`) and `:1587`
  (`this.soundboard = msg.soundboard`), with no check in between.
- **Mechanism:** Svelte 5.57 turns `style:` directives into one string
  (`append_styles` in `svelte/src/internal/shared/attributes.js:98-110`:
  `' ' + key + ': ' + value + ';'`) and assigns it to `dom.style.cssText`
  (`style.js:41`). A value containing `;` therefore adds declarations of its
  own. The honest server refuses anything but `#rrggbb` (`ws.rs:3358`
  `check_color`), so only a hostile server can send such a value. Two clients
  receive it: the desktop app, and the web client of an honest server whose
  user has also added the hostile one.
- **Payload → result:** a server lists a group with
  `color: "#000; position:fixed; inset:0; z-index:2147483647; background-image:url(https://evil.example/overlay.png)"`.
  In Chromium the swatch's style attribute became
  `background: url("https://evil.example/overlay.png") rgb(0, 0, 0); position: fixed; inset: 0px; z-index: 2147483647;`.
  It covered the whole 1280 px viewport, and a request went to
  `https://evil.example/overlay.png`. The same holds for `--c` (the sound's
  colour).
- **Impact:** no script runs. Inline style cannot read attributes, so the key
  stays safe. What the server can do:
  - Draw any picture over the whole window, including over the server rail
    and over other servers' panes. That is UI redress: a fake dialog or a
    fake "server says…".
  - Take every click, which locks the user out of the app while that server
    is selected. The selection is remembered, so this survives a reload.
  - Learn that, and when, the member list was opened (a beacon to any host).
- **Suggested fix:** check colours on receipt, as `readCard` and `readSkin`
  already do for cards and skins (`cases.ts:27-37`). Take `g.color` and
  `s.color` only if they match `/^#[0-9a-f]{6}$/i`, and drop them otherwise.
  Doing it in the reader (one place, at `ready`, `group*` and `sounds`
  frames) is better than doing it at each sink. As a second layer, set
  colours with `el.style.setProperty(name, value)` through an action instead
  of `style:`, because `setProperty` takes one value and cannot add
  declarations.
- **Suggested test:** a unit test of the reader (a colour with `;`, `url(`,
  or 3/8 hex digits is dropped). An e2e step in `e2e/smoke.mjs` style, with a
  fake server frame whose group colour carries `;position:fixed`, asserting
  that the swatch's computed `position` is `static`.

### R17-2: render cost of hostile markup (low)

- **Where:** `client/src/lib/markup.ts:47-55` (`closing` scans to the end of
  the text for every opening mark that does not close, which is quadratic),
  `Rich.svelte:22-44` (one element per mark; one `role=button` span with two
  listeners per spoiler), and `Chat.svelte:752` (every loaded message stays
  in the DOM: no virtualisation).
- **Payload → result:** 4000-character messages (`MAX_CONTENT_LEN`,
  `proto.rs:15`), 50 of them mounted with `Rich`, in Chromium:

  | content | mount + layout | DOM nodes |
  |---|---|---|
  | benign prose | 40 + 17 ms | 100 |
  | `'*a'.repeat(2000)` | 1361 + 261 ms | 50 100 |
  | `'\|\|a'.repeat(1333)` (spoilers) | 1696 + 193 ms | 66 700 |
  | `'*a '.repeat(1333)` (opens, never closes) | 1121 + 8 ms | 100 (all parse time, ~22 ms a message) |
  | `'**'.repeat(8)+'a'+'*x'…` (depth 8) | 1204 + 239 ms | 50 000 |

- **Impact:** a member within their message budget can post one page of
  such messages. Every reader who opens the channel then loses about 2 s of
  main thread per page, and each page adds tens of thousands of nodes. These
  also stay mounted while scrolling back, because nothing is unmounted. It
  is bounded, so it does not hang the tab for good. Nesting is capped at 8
  (`markup.ts:88`), which is what keeps it bounded.
- **Suggested fix:**
  - Make `closing` linear. One option is to precompute, for each mark, the
    next valid close position. Another is to stop looking for a close once a
    mark has failed to close from an earlier position: the answer is the same
    for a later one.
  - Cap the number of formatted nodes per message (for example 500). Past
    the cap, show the rest as plain text.
  - Longer term, window the chat log (keep N messages mounted).
- **Suggested test:** in `markup.test.ts`, `parseMarkup('*a '.repeat(1333))`
  under 5 ms, and a count of nodes for `'||a'.repeat(1333)` at or below the
  cap.

### R17-3: bidi overrides inside links (low)

- **Where:** the server accepts U+202A–202E and U+2066–2069 in message text
  (`ws.rs:3411` checks only length and NUL, whereas names, topics, reasons,
  file names and pokes refuse `is_deceptive`). `URL_RE`
  (`markup.ts:15`, `[^\s<>"'\`]+`) takes them into a link. `Rich.svelte`
  shows the raw text, without isolation.
- **Payload → result:** `see https://files.example/report‮fdp.exe for details`.
  The screenshot shows `see https://files.example/report sliated rof exe.pdf`.
  Put at the end of a message, it reads `https://files.example/reportexe.pdf`,
  and the link fetches `report%E2%80%AEfdp.exe`. The override also turns
  around the rest of the paragraph.
- **Impact:** the old trick of hiding a file's extension, applied to links.
  It also lets one message display text that reads as something else, which
  the rules already forbid for file names and topics.
- **Suggested fix:**
  - In the client, end a URL at any bidi control (add
    `‪-‮⁦-⁩` to the excluded class).
  - Render each paragraph and each link with `unicode-bidi: isolate` (or
    inside `<bdi>`), so an override cannot leave its span.
  - Optionally, on the server, refuse U+202A–202E (the embeddings and
    overrides) in message content while keeping the isolates and marks that
    RTL writing needs. Note that signed content is refused rather than
    mended.
- **Suggested test:** `parseInline('https://a.example/x‮y')` yields a
  link whose `href` ends in `/x`, and a `protocol.rs` test if the server rule
  is taken up.

### R17-4: IDN homograph links (low)

- **Where:** `markup.ts:32` uses the matched text as both `text` and `href`,
  and `Rich.svelte:22-25` shows the text.
- **Payload → result:** `https://аррӏе.com/login` (Cyrillic а р р ӏ е)
  displays as `https://apple.com/login`, as the screenshot shows. The
  browser's address bar may later show punycode, but the chat does not.
- **Suggested fix:** show `new URL(url).host` as the browser would. Display
  the punycode form (`xn--…`) when the host mixes scripts or is in a
  confusable script, or always show the ASCII host after the text, for
  example as a title or a small label.
- **Suggested test:** the rendered text of that link contains `xn--`.

### R17-5: server-listed display data is not checked by the client (low)

- **Where:** `server.svelte.ts:1579-1587`. `mendMember` (`cases.ts:115`)
  checks only `card` and `skin`. Names, group names, channel names, sound
  names and the server's name are shown as received.
- **Impact:** text interpolation means none of it can become markup. But a
  hostile server can still send names with direction overrides, zero-width
  characters or any length. These rules are enforced on the honest server
  (`ws.rs:3687` `clean_name`, `is_invisible`). This matters where the client
  mixes servers: the inbox behind the bell, system notifications
  (`app.svelte.ts:402-406`) and the server rail. There, one server's
  "Admin ‮…" sits beside other servers' entries. Gap 16 covers stacked
  combining marks on the honest server only.
- **Suggested fix:** a `readName(v, max)` that applies the same character
  rules as `is_invisible` and a length cap, used when frames are read. A
  name that fails is shown as the short id.
- **Suggested test:** a fake `ready` with a member named `a‮b` is shown
  by id.

### R17-6: what the CSP leaves (info)

See §4. `img-src https: http:` and `style-src 'unsafe-inline'` are why R17-1
can draw and beacon. Neither can be dropped without changing how pictures
from other servers and Svelte's inline styles work.

### R17-7: download key in browser history (info, Known gap 11)

`Lightbox.svelte:281` (`external`) and `Attachments.svelte:89` open
`conn.fileUrl()` (`server.svelte.ts:2311`, which carries `?k=<fileKey>`) in a
new tab. The key then sits in browser history and the session-restore files.
`no-referrer` keeps it from leaking onward. This is already gap 11; nothing
new beyond the observation.

## 3. Sink inventory

There is no `{@html}`, `innerHTML`, `outerHTML`, `insertAdjacentHTML`,
`document.write`, `srcdoc`, `eval` or `new Function` anywhere in
`client/src` or `client/index.html`.

| Sink | Source | Sanitised how |
|---|---|---|
| `Rich.svelte:22` `<a href={n.href}>` | message text | `markup.ts:24-27`: `new URL()` and only `http:`/`https:`. `rel="noopener noreferrer nofollow"`. Bidi and IDN not handled (R17-3, R17-4) |
| `Rich.svelte` text, code, mentions | message text, member names | text nodes only. A mention needs `<@[0-9a-f]{64}>` |
| `Changelog.svelte:21` `<a href>` | `CHANGELOG.md`, bundled at build | same parser, `rel=noopener noreferrer` |
| `App.svelte:115,130`, `SettingsDialog.svelte:977,990` `href={offer.href}` / `u.href` | `info.desktop` of a server | `protocol.ts:85-97`: version `n.n.n`, path starts with `/desktop/`, same origin as the server, sha256 hex |
| `ServerRail:38`, `Sidebar:331`, `Dialogs:284` `src={iconUrl}`; `Avatar` `src={avatarOf()}` | `info.icon`, `member.avatar` | `${base}/api/avatar/${hash}`. `base` is `url.origin` of an http(s) address (`util.ts:334-354`; saved list re-filtered `app.svelte.ts:161`). Hash unchecked, but can only change the path on the same server |
| `UserCard:60`, `SettingsDialog:410` `style:background-image=url(JSON.stringify(…))` | `member.card` | `readCard` (64 hex) and a JSON-quoted CSS string |
| `SkinBand:24` `background-image` | `member.skin` | `readSkin` (bounded integers). SVG built from numbers, `encodeURIComponent`, `data:image/svg+xml` in CSS (no script) |
| `Attachments:70`, `Lightbox:308` `<img src>` | file bytes | `checkedUrl` / `checkedOriginal`: hash verified, type sniffed from bytes (`files.ts:178-182`, raster only). SVG is never shown |
| `Attachments:77-79` `<video>/<audio src>`, `:89` / `FileBrowser:334` `<a href download target=_blank rel=noopener>` | file hash and name in meta | `fileUrl`: `encodeURIComponent(name)`. Server sends `CSP: default-src 'none'; sandbox`, `nosniff`, sniffed MIME (`media.rs:58`) and `Content-Disposition` |
| `Ephemeral:69,83` `src/href={f.url}` | blob URL made by the client | own `blob:` |
| `style:background={g.color}` (Members, UserCard, Dialogs), `style:--c={s.color}` (Soundboard) | server's groups and sounds | **none in the client** (R17-1) |
| `style:background={TIER_COLOUR[…]}`, `ring()`, `glow()`, `halo()` | tier from `readItem` | constant table lookup |
| `Avatar:48` `style:--h={hue}` | derived from id | number |
| Positions (`style:left/top/width…`) | layout maths | numbers |
| `Soundboard:129` `style={place}` | built from `getBoundingClientRect` | numbers |
| `theme.js` `setProperty('--accent-*')` | own `localStorage` | `isFinite`, clamped |
| `T.svelte` / `i18n.fill` | translations and params (names) | params are filled after cutting at tags (`i18n.svelte.ts:88-99`) and in one pass, so a name with `<link>` or `{x}` stays text |
| System notification body | message text | `plainText`, ≤200 chars. Desktop: strings only, ≤500 (`desktop/main.js:541-545`) |
| `target="_blank"` | all six uses | all carry `rel="noopener"` (Rich adds `noreferrer`). Desktop's `setWindowOpenHandler` / `will-navigate` open only `http(s)` externally (`desktop/main.js:603-614`) |

## 4. CSP assessment

`web.rs:34` (and the identical `desktop/main.js:183`, checked equal by
`desktop/check.mjs`):

```
default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline';
img-src 'self' data: blob: https: http:; media-src 'self' blob: https: http:; connect-src *;
base-uri 'none'; form-action 'none'; frame-ancestors 'none'
```

- **Script injection, if one existed: stopped.** There is no `'unsafe-inline'`
  in `script-src`, so inline `<script>`, `on*=` attributes and `javascript:`
  URLs are blocked. `'self'` covers the bundled assets and also `/f/…` and
  `/api/avatar/…`. Those are served with a MIME type sniffed from an image,
  audio or video allow-list, or `application/octet-stream` (`media.rs:58-109`),
  plus `nosniff`, so a member's upload cannot be loaded as a script.
  `object-src` falls back to `'self'`, and nothing there is a plugin.
  `base-uri 'none'` stops `<base>` hijacks.
- **Clickjacking: stopped.** `frame-ancestors 'none'` is on every response of
  `static_file`, including the SPA fallback (`web.rs:480-520`). The
  `CLIENT_MISSING` page has no CSP but holds no client.
- **CSS injection: not stopped.** `style-src 'unsafe-inline'` is needed for
  Svelte's `style:` directives. Once a declaration can be injected (R17-1), it
  can position, cover and fetch. Selector-based exfiltration needs a
  stylesheet, which `style-src` allows only from `'self'` or inline `<style>`
  elements. Nothing in the client creates those from data, so attribute
  stealing is not possible.
- **Beacons: not stopped.** `img-src https: http:` and `media-src https: http:`
  are needed to show pictures from other servers. `connect-src *` is needed
  for multi-server. Together they would let an injected script exfiltrate
  anything. They matter only after an injection, which this review did not
  find.
- **Suggestions (defence in depth):**
  - Narrowing `img-src` to the servers in the list is not possible with a
    static header, so keep it.
  - Consider `require-trusted-types-for 'script'`. The client uses no HTML
    sinks, but Svelte 5 builds templates with `innerHTML` from compiled
    constants, so this needs a default policy that allows only those. Test
    before adopting.
  - Add `Cross-Origin-Opener-Policy: same-origin` to the page. The links
    already use `noopener`, so this is belt and braces.

## 5. Checked and upheld

- Message formatting is parsed into a tree and rendered as elements
  (`markup.ts`, `Rich.svelte`). `<img onerror>`, `[x](javascript:…)`,
  `javascript:alert(1)` and `<@…>` all render as text or as an inert mention.
  Only `http(s)` becomes a link (verified in Chromium).
- Nesting of marks is capped at depth 8 (`markup.ts:88`). Code blocks and
  quotes are linear.
- No `{@html}` or HTML sinks anywhere. `T.svelte` cuts translated text at its
  tags before filling params, so names cannot become markup.
- Pictures: raster only, and the type is sniffed from bytes on both ends.
  An SVG upload is an opaque download and is never inlined.
- File and picture responses: `CSP: default-src 'none'; sandbox`, `nosniff`,
  `no-referrer`, and `Content-Disposition` by sniffed type (`web.rs:150-200`,
  `300-345`).
- Server colours (`ws.rs:3358`), names (`clean_name`, `is_invisible`) and
  file, folder, topic and reason text (`is_deceptive`) are strictly checked
  on the honest server. R17-1 and R17-5 concern only a hostile server.
- Card and skin data are validated by the client (`cases.ts:27-37`). SVGs of
  skins are built from bounded numbers only.
- Desktop offers are restricted to the server's own origin and `/desktop/`
  (`protocol.ts:85-97`).
- Server addresses become `url.origin` of `http(s)` only (`util.ts:334-354`),
  and the saved list is re-filtered on load.
- Every `target="_blank"` has `rel="noopener"`. The page also sets
  `<meta name="referrer" content="no-referrer">` and a `Referrer-Policy`
  header.
- Desktop: `contextIsolation`, `sandbox`, no `nodeIntegration`. Navigation
  away from `app://schatter` is blocked, and only `http(s)` opens externally.
  The notification IPC takes strings only and cuts them short.
- `theme.js` reads only its own storage and passes numbers through
  `isFinite`. Themes are a fixed table: no theme or skin data from servers
  reaches CSS, apart from R17-1.
- Reactions: at most 20 emoji per message (`proto.rs:85`), rendered as text.

## 6. Open questions

1. Linux system notifications: the freedesktop spec allows `<b>`, `<a href>`
   and `<img>` markup in the body. Electron's libnotify backend is believed
   to escape the body when the daemon announces `body-markup`, but this was
   not verified here. If it does not, a message `<a href="…">` or
   `<img src="https://…">` becomes markup in the desktop app's notifications
   on some daemons. It is worth a check with `notify-send`-style daemons
   (dunst, GNOME).
2. Should message content refuse U+202A–202E on the server (R17-3)? Content
   is signed, so a refusal would also hit honest clients that let users paste
   such text. Fixing it in the client alone (isolation) may be enough.
3. Is a hostile second server in the multi-server web client part of the
   stated threat model? The architecture names the desktop app as the
   protection against a hostile *serving* server. It does not say what one
   connected server may do to the page of another. R17-1 and R17-5 assume it
   should be able to do nothing beyond its own panes.
4. The chat log keeps every loaded message mounted (R17-2). Is a bound on
   mounted messages planned?
