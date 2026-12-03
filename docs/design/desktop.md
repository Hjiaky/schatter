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
| Updates | No silent update. The app shows "Version x is available from <host>" when a server it is connected to offers a newer one (section 12). On the user's "Update" it loads the package, checks it against the size and hash the server gave, asks before restarting, and installs: the installer on Windows, the AppImage replaced on Linux. Where it cannot (not an AppImage, no HTTPS) the notice carries the download link. | ponytail: a silent updater needs signed releases; add it with code signing. |

## 3. The bridge

Renderer to main:

- `setVoiceState('off' | 'live' | 'muted' | 'deaf')` — the tray icon and its tooltip.
- `setUnread(n)` — a dot on the tray icon when `n > 0` (mentions and direct messages only).
- `setKeys({mute, deafen})` — accelerators, or `null` for none; answers with the names whose
  accelerator could not be registered.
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
- `onOpen(fn)` with `{server, channel}` when a notification is clicked.

Besides these, the bridge carries `version`; the screen share's sound on Linux (`shareAudio`,
`shareSources`, `sharePick`); whether video is encoded on the graphics card (`gpuEncoding`,
`setGpuEncoding`); and the app updating itself (`canUpdate`, `update`, `restartToUpdate`,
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
- Push to talk needs the key's release, which `globalShortcut` does not report.
  - **Stage 1:** push to talk works as today, while the app's window has the focus. Global: mute
    and deafen only.
  - **Stage 2:** talk to the portal over D-Bus directly (its `Activated` and `Deactivated`
    signals), one dependency (`dbus-next`). Built only if the spike shows that the release
    arrives on the operator's desktop. Windows and X11 need a keyboard hook instead
    (`uiohook-napi`, a native module): not designed.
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
  camera is refused everywhere: the client never asks for one.
- Navigation away from `app://schatter/` is refused; links open in the system browser
  (`shell.openExternal`, http and https only).
- The page's Content-Security-Policy is the server's, set as a header by the `app://` handler.
- Identity keys stay where the client keeps them now (the page's storage, inside the app's
  profile directory). ponytail: no keyring; add `safeStorage` if the profile directory is ever
  synced or shared.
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
- By hand, in `docs/testing.md`: tray colours on the real panel, a key pressed while another
  window has the focus, close and reopen from the tray, notification click, screen share picker.

## 10. Not known yet

1. Whether KDE shows the tray icon's four states legibly (spike, by eye).
2. Whether a global key arrives while another window has the focus (spike, by hand).
3. Whether the portal reports the release (decides stage 2).
4. The spike read a microphone level of zero: silent room or no sound, unknown.

## 11. Not built

Silent update, code signing, a macOS package, autostart at login, a keyring, an overlay in games,
per-app audio capture on Windows (on Linux the sound of a share is picked by program).

## 12. Download from the server

The repository is private, so there is no public release page to link to. The server hands the
app out itself.

- The operator puts the packages into `{data_dir}/desktop/`: `Schatter-<version>.AppImage`,
  `Schatter-<version>-setup.exe`. The server does not contain them (about 100 MB each: they do
  not belong in the binary) and does not build them.
- `GET /api/info` gains `desktop: {version, linux?, windows?}`, each package as
  `{url, sha256, size}`, built from what is in that directory at start. Absent when the directory is empty. Feature `desktop`.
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
  download`, checks `SHA256SUMS`, and sends the files over SSH; the container gets no GitHub
  credentials).

**What this means for trust.** Whoever runs a server can hand its visitors any program under
that name. In the browser a server can only touch its own page; the app holds the user's
identity key for every server. So: the client offers the download only from the server whose
page it was loaded from, the app's notice names the server that offers the version, and the
Windows installer is unsigned until there is a certificate (Windows shows a warning on first
start). Signing both packages and checking the signature in the app is the real fix and is not
in this design; it weighs more since the app installs what a server offers when its user says
so. Not tried on a real machine yet: the installer run on Windows (`--updated /S --force-run`)
and the restart into the new AppImage.

## 13. Release build on GitHub

`.github/workflows/release.yml`, started by pushing a tag `v<version>`:

1. `linux` (ubuntu-latest) and `windows` (windows-latest): check out, build the client, build
   the package with `electron-builder`, upload it as an artifact. The tag must equal the
   version in `desktop/package.json`, or the job fails.
2. `release`: collects both packages, writes `SHA256SUMS` (`sha256sum` over both), creates the
   GitHub release for the tag with the three files. Actions are pinned by commit hash;
   `permissions: contents: write` on this job only.
3. The server binary is not built here: it is built in the container it runs in.

What the hashes are good for, and what not:

- They prove a file is the one the release build produced, to someone who gets `SHA256SUMS`
  from GitHub. That is the operator at deploy time today, and everyone once the repository is
  public.
- The server lists each package's SHA-256 in `/api/info` (`desktop.linux.sha256`, …) and the
  download entry shows it. From the same server that hands out the file this proves nothing
  against that server; it lets a user compare with the release page.
- They are not a signature. Nobody can check them without a trusted copy of the list.
  ponytail: build provenance (`actions/attest-build-provenance`) is free for public
  repositories only; turn it on when the repository is opened.

Cost: a private repository has 2000 free minutes a month and Windows minutes count double; one
release is roughly 15 to 20 counted minutes (estimate, not measured).
