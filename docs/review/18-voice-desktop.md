# Review 18: browser voice and the Electron desktop shell

Gap report only. No code was changed.

## 1. Scope

Read in full or in the relevant parts:

- `client/src/lib/voice.svelte.ts` (join/leave, negotiation, tracks, screen share, microphone
  refresh and test, soundboard), `client/src/lib/sounds.svelte.ts`, `client/src/lib/floor.ts`.
- The voice frames in `client/src/lib/server.svelte.ts:1218-1229` and the update offer in
  `client/src/lib/app.svelte.ts:241-297`, `client/src/lib/protocol.ts:85-98`.
- `desktop/main.js`, `desktop/preload.js`, `desktop/update.js`, `desktop/build.mjs`,
  `desktop/check.mjs`, `desktop/package.json`, `desktop/package-lock.json` (Electron version).
- `docs/ARCHITECTURE.md` → "Desktop app download", "Desktop shell", "Voice", "Screen sharing",
  "Security notes", Known gaps (18 in particular); `docs/design/desktop.md`,
  `docs/design/desktop-plan.md`.

Not in scope: the server's voice engine, the native client, the release workflow beyond
whether it uses the lockfile.

## 2. Findings

| ID | Severity | Where | Short |
|---|---|---|---|
| R18-1 | medium | `client/src/lib/voice.svelte.ts:704-734` | Microphone fetched by `refreshInput` is never stopped when the call ends or `replaceTrack` fails: mic stays on after leaving |
| R18-2 | medium | `desktop/package.json:16-38`, `desktop/main.js:11-16` | No Electron fuses; test switches (`SCHATTER_CLIENT`, `--auto`) honoured in the packaged app |
| R18-3 | low | `client/src/lib/voice.svelte.ts:512-516`, `desktop/main.js:133-180` | An aborted share leaves the Linux virtual sink, its links and a 2 s `pw-dump` sweep running until quit |
| R18-4 | low | `client/src/lib/voice.svelte.ts:1288-1309`, `client/src/lib/server.svelte.ts:1218-1223` | A server decides how many remote audio players the client builds; `sdp`/`screen` are not type-checked |
| R18-5 | low | `desktop/main.js:202-203,446` | `media` is granted without looking at `mediaTypes`: the camera is granted though the client never asks for it |
| R18-6 | low | `desktop/package-lock.json:1447-1449` | Electron locked at 44.11.3; 44.11.6 (2026-11-24) and 45.5.0 exist |
| R18-7 | low | `client/src/lib/voice.svelte.ts` (no `ended`/`devicechange` on the microphone) | A microphone that is unplugged mid-call goes silent without a word |
| R18-8 | low | `desktop/main.js:539-558` | Notification map keyed by message id grows for as long as `close` is not emitted |
| R18-9 | info | `desktop/update.js:43-69`, `desktop/main.js:282-325` | Update: besides Known gap 18, a hostile server's very high version locks out every honest update |
| R18-10 | info | `desktop/main.js:379-536` | IPC handlers do not check the sender frame |
| R18-11 | info | `desktop/main.js:183-186` | The page's CSP allows images/media from any `http:`/`https:` host inside the privileged shell |

### R18-1 — microphone left on after `refreshInput` (medium)

- **Where:** `client/src/lib/voice.svelte.ts:704-734`.
- **What:** `refreshInput` acquires a new stream (`acquire()`), builds the mixer, then awaits
  `this.sender?.replaceTrack(mic.out)` and only afterwards stops the old stream and stores the new
  one. Between the `buildMic` gen check and the end there is no further check, and the `catch`
  only sets `this.error`; it never stops `stream` or closes `mic`. Two paths reach it:
  1. The user leaves (or the connection drops: `release()`) while `replaceTrack` is in flight.
     `release()` sets `this.stream = null` and closes the peer connection; `replaceTrack` rejects
     (closed connection) or resolves and `this.stream.getTracks()` throws on `null`. Either way
     the new capture is orphaned, `wanted()` is false so not even an error is shown.
  2. `replaceTrack` rejects while still in the call: the new capture is orphaned next to the old.
- **Impact:** the microphone stays captured (browser/OS recording indicator on, the mixer's
  worklet running) after the person has left voice, until the tab or app is closed. In the
  desktop app that is until Quit, which can be days because closing only hides the window.
- **Scenario:** in a call, open Settings → Voice, pick another input device (or toggle noise
  suppression) and press Leave within the ~100 ms the device switch takes, or have the
  connection drop at that moment.
- **Known gaps?** no.
- **Fix:** in `refreshInput`, keep `stream`/`mic` in outer variables and in `catch` (and after
  `replaceTrack` when `!wanted()`) stop the stream and `closeMic(mic)` unless they became
  `this.stream`/`this.mic`. Same pattern in `start()` (`acquire` succeeded, `buildMic` threw) and
  `startTest()`.
- **Test:** a client unit test with a fake `mediaDevices` whose `replaceTrack` resolves after
  `leave()` was called: every track handed out must be `stop()`ped.

### R18-2 — no fuses; test switches in the packaged app (medium)

- **Where:** `desktop/package.json:16-38` (no `electronFuses` block), `desktop/main.js:11-16`
  (`--auto`, `--probe-lock`, `SCHATTER_CLIENT` read whatever `app.isPackaged` says).
- **What:** the packaged app keeps Electron's default fuses: `RunAsNode`,
  `EnableNodeOptionsEnvironmentVariable`, `EnableNodeCliInspectArguments` on;
  `OnlyLoadAppFromAsar`, `EnableEmbeddedAsarIntegrityValidation`, `EnableCookieEncryption` off.
  `SCHATTER_CLIENT` replaces the whole page with files from any directory while keeping the
  origin `app://schatter` — and with it the identity keys in that origin's storage and the
  bridge (update, global keys, `pactl`).
- **Impact:** something that can start the app with an environment variable or an argument
  (another program of the same user, a shortcut someone edited, a `.desktop` file) runs its own
  code as the app, with every server identity the app holds, and the Windows installer path is
  a signed-looking (once signed) `Schatter.exe` that runs arbitrary Node (`ELECTRON_RUN_AS_NODE`).
  Local and same-user, so it does not beat an attacker who can already read the profile
  directory (keys are not in a keyring, `docs/design/desktop.md` §7), which is why medium and
  not high; it matters as soon as the packages are signed (Known gap 18's fix) because the
  signature then vouches for a program that runs anything.
- **Scenario:** `SCHATTER_CLIENT=/tmp/evil ./Schatter-0.1.12.AppImage` loads
  `/tmp/evil/index.html` as `app://schatter/` and reads `localStorage`.
- **Known gaps?** no (gap 18 covers signing, not fuses).
- **Fix:** `build.electronFuses` in `package.json`: `runAsNode: false`,
  `enableNodeOptionsEnvironmentVariable: false`, `enableNodeCliInspectArguments: false`,
  `onlyLoadAppFromAsar: true`, `enableEmbeddedAsarIntegrityValidation: true`,
  `enableCookieEncryption: true`. Read `SCHATTER_CLIENT` and `--auto` only when
  `!app.isPackaged` (the plan's packaged `--auto` run can use a build-time flag instead).
- **Test:** in `check.mjs` (or the release workflow) run `npx @electron/fuses read --app` on the
  built package and fail on any fuse in the wrong state; start the packaged app with
  `SCHATTER_CLIENT` set and require `CHECK origin` to still load the bundled client.

### R18-3 — aborted share leaves the Linux share sound running (low)

- **Where:** `client/src/lib/voice.svelte.ts:512-516` (abort branch), with
  `captureDisplay` → `addDesktopAudio` (`:1384-1407`) having already called
  `schatterDesktop.shareAudio(true, …)`; `desktop/main.js:133-180`.
- **What:** when the call ended or was replaced during the picker (`gen !== this.gen`), or the
  capture has no video track, the tracks are stopped but `shareAudio(false)` is not called
  (`stopShare` is the only caller apart from `dropParked`). Main keeps the `schatter_share`
  null sink loaded, the links of every other program into it, and `setInterval(sweep, 2000)`
  running `pw-dump` (64 MiB buffer) and `pw-link` every two seconds.
- **Impact:** CPU and a virtual microphone carrying all system sound until the next share or
  Quit. No exposure to servers (nothing is sent), so low.
- **Scenario:** Linux app, join voice, press Share, then Leave (or lose the connection) while the
  portal's picker is open, then pick a window.
- **Known gaps?** no.
- **Fix:** call `window.schatterDesktop?.shareAudio(false)` in that branch (and in `catch` when
  `captureDisplay` resolved but something later threw), or make `captureDisplay` own the
  cleanup of what it set up.
- **Test:** client test with a fake bridge: start a share, bump `gen` before the capture
  resolves, assert `shareAudio(false)` was called.

### R18-4 — remote tracks unbounded; voice frames not type-checked (low)

- **Where:** `client/src/lib/voice.svelte.ts:1288-1309` (`onTrack`),
  `client/src/lib/server.svelte.ts:1218-1223`.
- **What:** every remote track whose stream id is not `screen-…` becomes a `new Audio()`, an
  analyser meter and a `remotes` entry, keyed by the stream id the server chose. There is no cap
  and nothing ties the id to a member in the channel; entries go when a `voice_state` says that
  user left, or the track ends. `knownScreens` likewise. `voice_answer`/`voice_offer` pass
  `msg.sdp` and `msg.screen` on without checking they are a string / an object of strings; a
  wrong type throws inside the negotiation queue, which then does one rejoin.
- **Impact:** a hostile or broken server can make the client build thousands of audio elements
  and meters (memory, CPU on the meter timer), and in the app that hurts every server the app is
  connected to, since all share one renderer. It can also name a stream after another member so
  their speaking indicator lights (it relays the audio anyway, so this misleads only about who).
- **Known gaps?** no.
- **Fix:** accept a remote voice track only for a stream id that is a member currently in this
  channel per `conn.voice`, at most one per member, and ignore the rest; cap `knownScreens` the
  same way. Check `typeof msg.sdp === 'string' && msg.sdp.length <= N` and the shape of
  `msg.screen` in `server.svelte.ts` before calling the hooks.
- **Test:** client test: an offer with 500 audio m-lines of made-up stream ids builds at most as
  many players as members in the channel; `voice_offer` with `sdp: 5` changes nothing.

### R18-5 — camera granted with the microphone (low)

- **Where:** `desktop/main.js:202-203`, `:446`.
- **What:** `permit` grants Electron's `media` permission for `app://schatter` without looking
  at `details.mediaTypes`, so `getUserMedia({video: true})` is granted silently, with no prompt,
  in the app. The client never asks for a camera (`getUserMedia` only with `audio`,
  `voice.svelte.ts:1158,1167,1394`).
- **Impact:** only matters if script runs in the page that should not (e.g. an XSS through
  server content); then the camera is one call away with no prompt. Least privilege.
- **Known gaps?** no.
- **Fix:** in the request handler, for `media` require `details.mediaTypes` to be exactly
  `['audio']`; refuse `video`.
- **Test:** in `check.mjs`, `navigator.mediaDevices.getUserMedia({video:true})` must reject with
  `NotAllowedError`.

### R18-6 — Electron patch level (low)

- **Where:** `desktop/package-lock.json:1447-1449` (`44.11.3`); release jobs run `npm ci`
  (`.github/workflows/release.yml:26,56`), so the lock decides.
- **What:** `npm view` on 2026-12-01: 44.x is at 44.11.6 (2026-11-24), latest is 45.5.0. 44 is
  still among the supported majors; three patch releases behind, which usually carry Chromium
  security fixes.
- **Known gaps?** no.
- **Fix:** bump the lock to the newest 44.x before the next release; plan the move to 45.
- **Test:** none in code; a release checklist line, or a CI step comparing the lock with
  `npm view electron@44 version`.

### R18-7 — unplugged microphone goes silent (low)

- **Where:** `client/src/lib/voice.svelte.ts` — the only `ended` listeners are on the share's
  video (`:522`) and remote tracks (`:1306`); there is no `devicechange` listener anywhere in
  `client/src`.
- **What:** a USB headset unplugged during a call ends the local track; the sender keeps sending
  silence, the meter shows nothing, no notice, no fallback to the default device (which
  `acquire` would do, `:1155-1167`).
- **Impact:** usability; the person thinks they are heard. Not a security issue.
- **Known gaps?** no.
- **Fix:** on the microphone track's `ended` (and on `devicechange` when the saved device
  disappears) call `refreshInput()` (after fixing R18-1) and show a notice.
- **Test:** client test with a fake track that fires `ended`: `acquire` is called again.

### R18-8 — notification map grows (low)

- **Where:** `desktop/main.js:539-558`; tags are message ids (`app.svelte.ts:407`), poke ids
  (`:519`) or reaction keys (`:463`), so almost every notification has a new tag.
- **What:** each `Notification` is kept in `shown` until its `close` event; Electron documents
  that `close` is not emitted in every case (e.g. toasts that time out into the Action Center on
  Windows). A tray app that runs for weeks keeps one object per notification.
- **Impact:** slow memory growth in main; a busy server with many mentions speeds it up.
- **Known gaps?** no.
- **Fix:** cap `shown` (e.g. 50, oldest out) or drop entries on `click`/after a timeout.
- **Test:** `--auto` check that sends 1000 notifications with distinct tags and asserts
  `shown.size` stays at the cap.

### R18-9 — update: version lock-in on top of Known gap 18 (info)

- **Where:** `desktop/update.js:43-69`, `desktop/main.js:282-325`.
- **What:** the update path itself holds up (see §5). What it cannot do is documented as gap 18:
  the hash comes from the same server as the file. One consequence is not written there: a
  server that offers `999999.0.0` (the `VERSION` pattern allows six digits per part) and is
  installed once leaves the app refusing every honest update afterwards, because `newer()` never
  lets a version go back, and the notice no longer appears.
- **Known gaps?** 18 (partly).
- **Fix:** with the release key gap 18 asks for, the lock-in goes too (an unsigned version is
  never installed). Until then, add the sentence to gap 18.
- **Test:** none until signing exists.

### R18-10 — IPC sender not checked (info)

- **Where:** every `ipcMain.on`/`ipcMain.handle` in `desktop/main.js:379-588`.
- **What:** handlers ignore `event.senderFrame`. Today only the main frame of the one window
  gets the preload (no `nodeIntegrationInSubFrames`, no `webviewTag`, CSP keeps frames to
  `'self'`), so nothing else can reach them. Defence in depth for a later iframe or second
  window.
- **Fix:** one wrapper that returns early unless `isOurs(e.senderFrame?.url)` and
  `e.senderFrame === win.webContents.mainFrame`.
- **Test:** none needed now.

### R18-11 — remote images inside the privileged shell (info)

- **Where:** `desktop/main.js:183-186` (same string as `server/src/web.rs`).
- **What:** `img-src … https: http:` and `media-src … https: http:` let any message's image link
  load from any host inside `app://schatter`. Scripts stay `'self'`, so no code runs, but every
  image tells its host the user's address and that they are online (in the app, for every
  server they are on). By design for the web client; worth a line in the architecture since the
  app's trust model differs.
- **Known gaps?** no.

## 3. Electron hardening checklist

| Setting | Value | OK? |
|---|---|---|
| `nodeIntegration` | `false` (`main.js:598`) | ok |
| `contextIsolation` | `true` (`main.js:599`) | ok |
| `sandbox` | `true` (`main.js:600`); not turned off in packaged runs (`--no-sandbox` only in `check.mjs` under CI) | ok |
| `webSecurity` | default (`true`) | ok |
| `allowRunningInsecureContent` | default (`false`) | ok |
| `webviewTag` | default (`false`) | ok |
| `nodeIntegrationInSubFrames` | default (`false`) | ok |
| Page origin | only `app://schatter/` from the bundled `client/` (`main.js:432-444`); path resolved and kept under `root`; no remote page is ever loaded | ok |
| `SCHATTER_CLIENT` / `--auto` in packaged build | honoured | **no** (R18-2) |
| CSP | server's string set as a header on every `app://` response; `check.mjs` compares with `web.rs` | ok (R18-11 info) |
| `will-navigate` | refuses everything but `app://schatter`; `http(s)` to the system browser (`main.js:606-610`) | ok |
| `setWindowOpenHandler` | always `deny`; `http(s)` to the system browser (`main.js:611-614`) | ok |
| `shell.openExternal` | only `^https?:` (`main.js:603-605`); no `file:`, `smb:`, custom schemes | ok |
| Permission request handler | `media`, `display-capture`, `notifications`, `fullscreen`, `clipboard-sanitized-write` for `app://schatter` only | ok except camera (R18-5) |
| Permission check handler | same set, same origin (`main.js:447`) | ok |
| Display media handler | only for frames of `app://schatter`; system picker on Wayland, native menu elsewhere; Windows loopback audio only with `restrictOwnAudio` honoured (`voice.svelte.ts:1374`) | ok |
| Device (HID/USB/serial) handlers | none set: Electron's default cancels the choosers | ok |
| `certificate-error` / `setCertificateVerifyProc` | not handled: Chromium refuses bad certificates | ok |
| DevTools / reload in packaged build | application menu removed (`main.js:429`); only Ctrl+Q and zoom handled | ok |
| Single instance | `requestSingleInstanceLock` (`main.js:211`) | ok |
| Fuses | none set | **no** (R18-2) |
| ASAR integrity | not enabled | **no** (R18-2) |
| Electron version | 44.11.3 locked; 44.11.6 / 45.5.0 available | patch behind (R18-6) |
| Code signing | none (Windows installer unsigned, AppImage unsigned) | **no** — Known gap 18 |
| Identity keys at rest | page storage in the profile, no `safeStorage` | design decision (`desktop.md` §7); not in Known gaps |

## 4. IPC inventory

Every channel the preload exposes (`desktop/preload.js:4-30`), what main does with it, and
whether a hostile server could misuse it. A server cannot call the bridge directly: it only
sends frames to the bundled client, which decides. So "abuse" below means: what a server could
achieve by steering the honest client, or what script injected into the page could do.

| Bridge member | Channel | Kind | Main's check | Abuse by a hostile server / injected script |
|---|---|---|---|---|
| `version` | `version` | sendSync | none needed | none |
| `canUpdate` | `update-can` | sendSync | none needed | none |
| `setVoiceState` | `voice-state` | send | one of four states (`main.js:379-382`) | none |
| `setUnread` | `unread` | send | `Number(n) \|\| 0` | dot on the tray only |
| `setBackground` | `background` | send | `#rrggbb` only; written to `look.json` | window colour only |
| `setWords` | `words` | send | fixed names, strings, control chars removed, 40/200 chars (`main.js:237-250`) | tray text only |
| `setKeys` | `keys` | invoke | `keyOk` rule; register before unregister (`main.js:490-514`) | script could grab a global key combination with a modifier; cannot read keystrokes |
| `notify` | `notify` | send | strings cut to 200/500/100/500/100 (`main.js:541-559`) | a server already makes the client show notifications with its text; map growth (R18-8) |
| `flash` | `flash` | send | only `true` starts, never on a focused window | blink only |
| `shareAudio` | `share-audio` | invoke | `pickOk` (≤64 names, ≤80 chars); names never reach a command; fixed `pactl` arguments | script could route all programs' sound into the virtual source (local only, nothing sent unless shared) |
| `shareSources` | `share-sources` | invoke | none needed | page learns which programs play sound and their media titles; script could send that to a server |
| `sharePick` | `share-pick` | invoke | `pickOk` | as `shareAudio` |
| `gpuEncoding` | `gpu-encoding` | sendSync | none needed | none |
| `setGpuEncoding` | `gpu-encoding-set` | invoke | `on === true` | toggles a Chromium feature at next start |
| `update` | `update` | invoke | `offerOk`: HTTPS, exact `/desktop/<name>` path, no credentials/query/fragment, newer `n.n.n`, 64-hex hash, size ≤ 1 GiB; one download at a time (`update.js:54-69`, `main.js:282-299`) | Known gap 18: a server the user joined can hand over its own program once the user presses Update; R18-9 |
| `restartToUpdate` | `update-restart` | invoke | only a loaded and re-hashed package (`main.js:301-325`) | runs what `update` loaded, on the user's second click |
| `onUpdateProgress` | `update-progress` | main → page | — | — |
| `onKey` | `key` | main → page | — | — |
| `onOpen` | `open` | main → page | echoes what `notify` was given | — |

## 5. Checked and upheld

- **SDP from the server** goes only to `setRemoteDescription` after `tuneOpus`/`preferPayloads`,
  plain string work with linear regexes; a failure ends in one rejoin (`enqueue`,
  `voice.svelte.ts:1248-1260`), not a crash. Voice frames from servers other than the one in
  the call are dropped (`conn !== this.conn`).
- **Cleanup on leave/disconnect:** `release()` (`voice.svelte.ts:1199-1246`) stops the local
  stream, closes the mixer, the peer connection, every remote player and meter, the share and
  the parked share (with `shareAudio(false)`), the stats and meter timers; it bumps `gen` so late
  async work is dropped. `start()` and `startTest()` stop a stream that arrives after the
  generation changed. The microphone test is stopped when the settings dialog closes
  (`SettingsDialog.svelte:76,119`). Exceptions: R18-1, R18-3.
- **Screen share:** nothing is received unasked (`watch`), a watched screen closes when its
  owner leaves, a share the server never announced is ended on refusal, Windows system sound is
  dropped unless Chromium confirms it left the app's own sound out (`:1370-1378`), and
  `selfBrowserSurface: 'exclude'` keeps the tab out of the picker.
- **Echo/autoplay:** echo cancellation, noise suppression and AGC default on
  (`settings.svelte.ts:101-102`); remote audio plays after the join click; a refused autoplay is
  ignored without breaking the call.
- **Gain past 100 %** is clamped to `MAX_VOLUME`; the soundboard's decoded cache is bounded by
  bytes (`keepSound`); local sounds are checked for type and 5 MiB (`sounds.svelte.ts:51-62`).
- **`floor.ts`:** every reading is checked for finite positive numbers, `floorHold` is bounded
  (2^16 steps, capped at 240 s), a reading that says nothing changes nothing.
- **`app://` handler:** path decoded, resolved and required to stay under the client directory;
  bad escapes end in 404.
- **Update download:** HTTPS through Chromium's stack (bad certificates refused, no handler
  overrides that), `redirect: 'error'`, no credentials, `wx` + `0600` so an existing file or
  symlink is not written through, 30 s idle / 30 min total / size cap / first byte past the size
  abort, file removed on any mismatch, hash taken again right before it is run, no downgrade
  (`newer`), only on two clicks, host (not server name) shown. The client binds the offer's URL
  to the origin of the server that sent it (`protocol.ts:95-96`). Linux replacement is a rename
  in the same directory; the old name is removed only when it was the release name.
- **Navigation and links:** no remote origin ever becomes the page; only `http(s)` goes to the
  system browser.
- **Global keys:** nothing is grabbed until the user picks a key; Shift-only and bare letters
  refused in main too.
- **Linux `pactl`/`pw-link`:** fixed arguments and numeric port ids from `pw-dump`; program
  names from the page are only compared, never passed to a command.
- **Build:** `build.mjs` copies `client/dist` and runs `electron-builder` with `publish: null`;
  nothing is fetched or published from there.

## 6. Open questions

1. Does Electron 44 on Linux escape notification body text for notification servers that
   support `body-markup`? If not, a message's text could carry markup (links, images) into the
   system notification. Not verifiable here without a desktop session.
2. Servers that use a self-signed certificate (supported by the server) cannot be reached from
   the app, since it rejects bad certificates without a prompt. Intended? If a way in is ever
   added, it must pin per host and never accept for the update download.
3. Should identity keys move to `safeStorage` now that the app can install code from a server
   (R18-2 weighs more without it)? `desktop.md` §7 lists it as "ponytail"; it is not in Known
   gaps.
4. The AppImage needs unprivileged user namespaces or a SUID `chrome-sandbox` for the renderer
   sandbox; on Ubuntu 24.04+ with AppArmor's restriction it may not start. What are users told
   to do — `--no-sandbox` would silently drop `sandbox: true`. Not documented.
