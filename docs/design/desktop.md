# Desktop app (Linux first)

Status: built. Tray, global keys, notifications, release build and the download from the server are in; "Not known yet" lists what still needs a person at a real desktop, and "Not built" what was left out.

## 1. What it is for

The browser tab does everything except three things the operator asked for:

1. A tray icon that shows the voice state (not in voice, in voice, muted, deafened) and keeps the
   app running when the window is closed.
2. Keys that work while another window has the focus: mute, deafen, push to talk.
3. Notifications that open the right channel, without a browser's permission prompt.

Nothing else is a reason for the app. It is the same client, in its own window.

## 2. Decisions

| | Decision | Why |
|---|---|---|
| Shell | Electron | Tauri on Linux runs on WebKitGTK, which ships with WebRTC off. Electron is Chromium: the voice code runs unchanged (spike: microphone, AudioWorklet, WebRTC loopback with Opus, camera, screen capture present). |
| Page | The app ships the built client (`client/dist`) and serves it from `app://schatter/` | The client already runs without a home server (`location.protocol` not http → no server until one is added) and talks to several servers. A fixed origin keeps identity keys and settings in one place whatever server is used. Loading the page from a server instead would bind keys to that server's origin and make the app useless offline. |
| Where the code lives | `desktop/` in this repo: `main.js`, `preload.js`, `package.json` | One version of client and shell. |
| Bridge | `window.schatterDesktop`, set by the preload script, absent in a browser | The client checks for it; no build flag, no second client build. |
| Platforms | Linux (AppImage) and Windows (installer, `.exe`). macOS: not built. | Operator asked for both. |
| Build | GitHub Actions, on a tag `v*`: one job on `ubuntu-latest`, one on `windows-latest`, each builds its own package (section 13). | No cross-building, and the same build for everyone. |
| Updates | No silent update. The app shows "Version x is available from <host>" when a server it is connected to offers a newer one (section 12). On the user's "Update" it loads the package, checks it against the size and hash the release key signed, asks before restarting, and installs: the installer on Windows, the AppImage replaced on Linux. Where it cannot (not an AppImage, no HTTPS) the notice carries the download link. | Offers the release key did not sign are not shown. |

## 3. The bridge

Renderer to main:

- `setVoiceState('off' | 'live' | 'muted' | 'deaf')` — the tray icon and its tooltip.
- `setUnread(n)` — a dot on the tray icon when `n > 0` (mentions and direct messages only).
- `setKeys({mute, deafen})` — accelerators, or `null` for none; answers with the names whose
  accelerator could not be registered.
- `talkWay()` — how the key to talk can be heard while another program is in front: `look`,
  `portal`, `none`, or null on a system there is no way for.
- `setTalkKey({code, types, call, words} | null)` — the key to hear, by its place; what it types there
  and what it is for are for the desktop's own dialog. Held to its form in main (`keyOf`).
- `notify({title, body, tag, server, channel})` — a system notification.
- `flash(on)` — the taskbar icon blinks (`flashFrame`) or stops. Only `true` starts it, and main
  does not start it on a focused window; focusing the window stops it.
- `setBackground('#rrggbb')` — the theme's main surface. The window takes it as its background and
  keeps it in `look.json` in its data directory, so the next start is not white before the page has
  loaded ([identity.md](identity.md), section 7.4).
- `setWords({show, mute, deafen, leave, quit, off, live, muted, deaf, tray})` — the tray's menu, its
  tooltip by voice state, and the note the first time the window closes to the tray, in the language
  the page is in. Main takes only these names, only text, without control characters and cut short
  (40 characters, 200 for `tray`), and keeps English for whatever it did not get.

Main to renderer:

- `onKey(fn)` with `'mute' | 'deafen'` from a global key, or `'leave'` from the tray's menu.
- `onTalk(fn)` with `{held, state, key}`: what the key to talk does, said again every quarter of a
  second while it is held; how it stands with it (`off`, `asked`, `on`, `refused`); and what the
  desktop calls the key, where the desktop chose it.
- `onOpen(fn)` with `{server, channel}` when a notification is clicked.
- Not on the bridge: `trim`, to the preload script itself, when the window has been out of sight
  for a while (section 14). The page does not see it.

Besides these, the bridge carries `version`; the screen share's sound on Linux (`shareAudio`,
`shareSources`, `sharePick`); what the window picked for a share is called, told once
(`shareTitle`); whether video is encoded on the graphics card (`gpuEncoding`,
`setGpuEncoding`); and the app updating itself (`canUpdate`, `offerSigned`, `update`, `restartToUpdate`,
`onUpdateProgress`). The preload script (`desktop/preload.js`) exposes these and nothing else
with `contextBridge`, and main takes a message only from the main frame of the app's window at
`app://schatter`. `nodeIntegration` off,
`contextIsolation` on, `sandbox` on. The page gets no file access and no Node.

## 4. Tray

- Four icons, drawn as PNG: grey (not in voice), green (in voice), red with a struck microphone
  (muted), red with struck headphones (deafened). The green and the red are the interface's accent
  and danger hues, made stronger; `icons.mjs` draws them and the app's icon.
- Left click: show or hide the window. Menu: Show, Mute, Deafen, Leave voice, Quit.
- Closing the window hides it; voice goes on. Quit is in the tray menu and on Ctrl+Q. The first
  close shows one notification saying so.
- A second start of the app shows the running window (`requestSingleInstanceLock`).

## 5. Global keys

- Mute and deafen: Electron's `globalShortcut`. On Wayland this goes through the desktop's
  GlobalShortcuts portal (spike: registration succeeds under KDE Wayland). The desktop may ask the
  user to confirm the keys once.
- Push to talk needs the key's release, which `globalShortcut` does not report, and must leave the
  key to the game. So it is not registered but looked at (`talk.js`): on X11 `XQueryKeymap`, on
  Windows `GetAsyncKeyState`, every 12 ms, that one key, only with push to talk, switched on, in a
  call, and while the window is not in front. Under Wayland the app talks to the GlobalShortcuts
  portal itself (`dbus.js`), for its `Activated` and `Deactivated`. The rules, and what lets go of
  the key, are in `docs/ARCHITECTURE.md`, "Desktop shell".
  - **koffi, not `uiohook-napi`:** a hook sees every key of every program and needs a thread and a
    message loop of its own; asking for one key's state needs neither. koffi brings its binaries, so
    a release compiles nothing. One look costs about 7 µs (Xvfb, Electron 44).
  - **A client for D-Bus of our own, not `dbus-next`:** that has not been touched since 2022, and
    what succeeds it still brings about a dozen packages. Five messages do not need them.
  - **The switch** is under Voice at push to talk, off at first, shown only in the app and where the
    app can say how it stands. It says what is looked at; that a key that writes sends while one
    types it elsewhere; which key the desktop took (Wayland); and where there is no way, why.
  - **The shortcut's name holds the key** (`talk-F8`): a desktop remembers what it allowed by that
    name, and would otherwise hold on to the key before.
- Keys are set in the settings dialog (Voice → "Keys that work in other programs"), in a section shown only in the app. No defaults: nothing
  is grabbed until the user picks a key.

## 6. Notifications

The client's `notify` calls the bridge when it exists, the browser's `Notification` otherwise.
Same rules as today (per-channel level, not while focused). A click shows the window and opens
the channel. No permission prompt in the app.

The taskbar icon blinks on the events chosen in the settings (Messages → "Blink the taskbar icon":
someone joining our voice channel, a direct message and a poke by default; someone sharing a screen
there or leaving it if asked for), only while the window is away, until it is focused. The choice is
`shouldBlink` in `lib/attention.ts`. A browser, or an app older than `flash`, blinks the tab's title
instead. Whether a taskbar shows the blinking is up to the system.

## 7. Permissions and safety

- Microphone and screen: granted to `app://schatter/` only, refused for every other origin. A
  camera is refused too, except for one request within ten seconds after the person pressed
  something and the page said that it is the camera's button (`allowCamera`).
- Navigation away from `app://schatter/` is refused; links open in the system browser
  (`shell.openExternal`, http and https only).
- The page's Content-Security-Policy is the server's, set as a header by the `app://` handler.
- Identity keys stay where the client keeps them (the page's storage, inside the app's profile
  directory), sealed with the system's keyring by `safeStorage` where there is one
  (`keyring.js`). What has to hold, and why the plain key goes only after a restart of the computer, is in
  [ARCHITECTURE.md](../ARCHITECTURE.md), "Identity files" and "Desktop shell".
- Screen share picker: on Wayland the portal's dialog picks (`desktopCapturer.getSources` shows
  it, and the one source it gives is taken); elsewhere the app shows its own menu of screens,
  then windows (`setDisplayMediaRequestHandler`).

## 8. Changes in the client

- `app.svelte.ts`: `notify` through the bridge; `onOpen`; `setUnread`.
- `voice.svelte.ts` or the component that owns the voice bar: `setVoiceState` in an effect;
  `onKey` for mute and deafen.
- `SettingsDialog.svelte`: the keys section.
- No change to the server and none to the protocol.

## 9. Checks

- A script starts the app with `--auto` (as the spike does), and fails unless: the page loaded
  from `app://`, the bridge exists, a voice state sent by the page reached the tray, a key
  event sent by main reached the page, navigation to `https://example.org` was refused.
- `node desktop/talk.check.mjs`: the key to talk without a window, with a keyboard and a portal of
  its own. `node e2e/talk.mjs`: the app in a call behind a terminal, on X11 and as on Wayland.
- By hand, in `docs/testing.md`: tray colours on the real panel, a key pressed while another
  window has the focus, close and reopen from the tray, notification click, screen share picker.

## 10. Not known yet

1. Whether KDE shows the tray icon's four states legibly (spike, by eye).
2. Whether a global key arrives while another window has the focus (spike, by hand).
3. Whether KDE's and GNOME's portals report the release (section 5: built, and tried against a
   stand-in only).
4. The spike read a microphone level of zero: silent room or no sound, unknown.

## 11. Not built

Silent update, code signing, a macOS package, autostart at login, an overlay in games,
per-app audio capture on Windows (on Linux the sound of a share is picked by program).

## 12. Download from the server

The repository is private, so there is no public release page to link to. The server hands the
app out itself.

- The operator puts the packages into `{data_dir}/desktop/`: `Schatter-<version>.AppImage`,
  `Schatter-<version>-setup.exe`. The server does not contain them (about 100 MB each: they do
  not belong in the binary) and does not build them.
- `GET /api/info` gains `desktop: {version, linux?, windows?}`, each package as
  `{url, sha256, size, sig?}`, built from what is in that directory at start. Absent when the directory is empty. Feature `desktop`.
- `GET /desktop/{file}`: no login, streamed, `Content-Disposition: attachment`, only names that
  match the two patterns above. The rate limit of the other public routes applies.
- Browser client: a "Get the desktop app" entry in the settings dialog (About), shown when the server
  offers a package for the visitor's system. Not shown inside the app.
- App: on connect, compares its own version with `desktop.version` of each server and shows the
  notice once per version. It never downloads or installs by itself; on the user's "Update" it
  does (`desktop/update.js`; the rules are in `docs/ARCHITECTURE.md`, "Desktop app download").
  The first version with the updater has to be installed by hand once.
- Hosted server: the deploy copies the packages into `data/desktop/` (a new step in
  `schatter-deploy`'s book: the operator's machine downloads the release with `gh release
  download`, checks `SHA256SUMS`, and sends the files, each `.sig` too, over SSH; the container gets no GitHub
  credentials).

**What this means for trust.** Whoever runs a server can hand its visitors any program under
that name. In the browser a server can only touch its own page; the app holds the user's
identity key for every server. So: the client offers the download only from the server whose
page it was loaded from, the app's notice names the server that offers the version, and the
Windows installer is unsigned until there is a certificate (Windows shows a warning on first
start). The app's updater does not trust the server: it takes only packages signed with the
release key it was built with (`desktop/update.js`, `desktop/sign.mjs`). That is not the code
signing Windows asks for, and does not cover a package loaded in a browser. Not tried on a real machine yet: the installer run on Windows (`--updated /S --force-run`)
and the restart into the new AppImage.

## 13. Release build on GitHub

`.github/workflows/release.yml`, started by pushing a tag `v<version>`:

1. `linux` (ubuntu-latest) and `windows` (windows-latest): check out, build the client, build
   the package with `electron-builder`, upload it as an artifact. The tag must equal the
   version in `desktop/package.json`, or the job fails.
2. `release`: collects both packages, writes `SHA256SUMS` (`sha256sum` over both), signs the
   packages for the updater if the secret `SCHATTER_RELEASE_KEY` is there, and creates the
   GitHub release for the tag with these files. Actions are pinned by commit hash;
   `permissions: contents: write` on this job only.
3. The server binary is not built here: it is built in the container it runs in.

What the hashes are good for, and what not:

- They prove a file is the one the release build produced, to someone who gets `SHA256SUMS`
  from GitHub. That is the operator at deploy time today, and everyone once the repository is
  public.
- The server lists each package's SHA-256 in `/api/info` (`desktop.linux.sha256`, …) and the
  download entry shows it. From the same server that hands out the file this proves nothing
  against that server; it lets a user compare with the release page.
- They are not a signature. Nobody can check them without a trusted copy of the list. The
  `.sig` beside each package is one, which the app checks when it updates itself.
  ponytail: build provenance (`actions/attest-build-provenance`) is free for public
  repositories only; turn it on when the repository is opened.

Cost: a private repository has 2000 free minutes a month and Windows minutes count double; one
release is roughly 15 to 20 counted minutes (estimate, not measured).

## 14. Memory

`node desktop/memory.mjs seed DIR` makes a server with a history (400 messages, 24 pictures) and
an app signed in to it; `node desktop/memory.mjs run DIR` starts the app on a copy of that and
measures every process in six states, three times, and prints the medians. The numbers are PSS
from `/proc/<pid>/smaps_rollup` in MB: a page shared by several processes counts in each for its
share, so the processes add up. Measured on Linux under xvfb with Electron 44.11.6, sandbox on.
There is no graphics card under xvfb: the GPU process there is Chromium's software renderer, and
its number says little about a real desktop. Windows was not measured.

Before (0.1.13):

| State | Main | GPU | Network | Zygotes | Audio | Page | Total |
|---|---|---|---|---|---|---|---|
| Started, signed in, idle | 95 | 75 | 28 | 29 | – | 79 | 307 |
| 400 messages scrolled through | 97 | 75 | 29 | 29 | – | 154 | 384 |
| Then hidden for a minute | 96 | 75 | 29 | 29 | – | 150 | 380 |
| In a call, watching a screen | 93 | 82 | 26 | 25 | 25 | 226 | 478 |
| A minute after the call | 94 | 74 | 26 | 26 | 25 | 190 | 435 |
| Then hidden for a minute | 94 | 74 | 26 | 26 | 25 | 189 | 436 |

After the two changes below, the page and the total (the other processes moved by 2 MB at most):

| State | Page | Total | Change |
|---|---|---|---|
| Started, signed in, idle | 81 | 309 | none: within what two runs differ by |
| 400 messages scrolled through | 137 | 368 | −16 |
| Then hidden for a minute | 130 | 359 | −21 |
| In a call, watching a screen | 184 | 431 | −47 |
| A minute after the call | 164 | 409 | −26 |
| Then hidden for a minute | 127 | 370 | −65 |

The states follow one another in one run, so a later one also shows what an earlier one left
behind; the two rows that each change accounts for by itself are named below.

What was changed:

- **The page trims when it is out of sight.** Thirty seconds after the window was hidden or
  minimised, and only outside voice, main sends `trim` to the preload script, which calls
  `webFrame.clearCache()`. By itself (without the next change): the page hidden after the call
  189 → 127, hidden with the long channel open 150 → 147. It is once for each time away; the
  page is not asked and cannot send or see the message.
- **A message row is laid out with flex, not grid** (`Chat.svelte`: `.msg` and the four buttons
  of its toolbar). Chromium keeps the track sizes of every grid, a row had five grids and a
  channel holds up to 2000 rows. By itself: 400 messages 154 → 137, that is 41 kB a row. The rows are drawn the same to the pixel (screenshots of both builds compared, with the
  toolbar shown by hover and by focus, and in a narrow window).

What the memory is, for whoever looks next:

- Started and idle, the page's JavaScript holds 5 MB of the 307 after a collection. The rest is Chromium: its code
  mapped into five processes and what each of them needs to exist. No switch tried changed that
  by more than 3 MB (`--js-flags=--optimize-for-size` −3, `--enable-low-end-device-mode` −1),
  and there is no spare renderer to switch off (`SpareRendererForSitePerProcess`: no change).
- A row of the chat costs about 140 kB (185 kB before): 78 DOM nodes, of which 12 are the four
  buttons of the toolbar that shows on hover, each with its icon, and about 40 kB of JavaScript
  (what Svelte keeps to update the row). `content-visibility: auto` on the rows saved 1 MB in
  400 and is not worth what it does to scrolling.
- The audio process (25 MB) starts with the first call and stays until the app quits. Neither
  suspending or closing the page's `AudioContext` nor `--audio-service-quit-timeout-ms` ended it.
- What a call leaves in the page is garbage, not a leak: after a collection the page's
  JavaScript holds 7 MB (5 when started, on another channel) and its DOM 1200 nodes (1000).

Looked at and left alone, because each changes something a user sees or weakens the app. The
numbers are measured unless they say otherwise:

| What | Saves | Costs |
|---|---|---|
| One toolbar for the row under the pointer or the focus, not one in every row | 20 MB in 400 rows (51 kB a row; up to 100 MB in a full channel) | The buttons of every row can be reached with Tab today; they would need another way |
| Fewer rows kept: `LOG_MAX` below 2000, or the rows let go while the window is hidden | 140 kB a row: 35 MB for every 250 | History has to be fetched and drawn again on the way back |
| Unloading the page while hidden | The page: 80 to 190 MB | No notifications, no voice, no unread dot while in the tray |
| `--disable-gpu` (no hardware acceleration) | Here 50 MB, with the software renderer; unknown on a graphics card | Drawing and video on the processor |
| Trimming also while the window is shown, after a call | Estimated up to 60 MB sooner (it is the same garbage) | A pause of the page with the user in front of it |
| Closing the `AudioContext` after a call | 5 MB and three threads | The tones for a poke or a key come late or not at all until it is open again |
| The network service inside the main process (`NetworkServiceInProcess2`) | 10 MB | One process less between the network and the rest; not a way Chromium is meant to run on a desktop. Not acceptable |
| Thumbnails let go of when their message is (`checkedUrl`, a gap the code names) | Up to 64 kB for each thumbnail seen since the start, 1 MB for one from another client. Not measured | Fetched again when scrolled back to |
| Avatars and faces as flex (`Avatar.svelte`, `.face`) | Estimated 3 to 7 kB for each member listed and each row that begins a speaker's turn. Not measured: the history here has one author | Nothing known; needs the same comparison of screenshots |
| Dialogs and games loaded when first opened | Estimated 1 MB of the page's 7 | A moment's wait at the first opening |
