# Desktop App Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An Electron app for Linux and Windows that runs the existing client with a tray icon, global mute and deafen keys and system notifications, handed out by the server and built by a GitHub release workflow with hashes.

**Architecture:** `desktop/` holds an Electron main process and a preload script; the built client (`client/dist`) is served inside the app from `app://schatter/`. The client talks to the shell only through `window.schatterDesktop`, which is absent in a browser. The server lists packages found in `{data_dir}/desktop/` in `/api/info` and serves them.

**Tech Stack:** Electron 44, electron-builder, plain JavaScript (ES modules, no bundler) in `desktop/`; Svelte 5 client; Rust/axum server; GitHub Actions.

**Spec:** `docs/design/desktop.md`

**Status:** built. Every task below is done and the boxes are left as they were written; the
plan is kept as the record of how it was built, not of how it is now. What it is now:
`docs/design/desktop.md` and `docs/ARCHITECTURE.md`, "Desktop shell". The step counts are
those of the time (the smoke test had 50 steps then).

## Global Constraints

- `nodeIntegration: false`, `contextIsolation: true`, `sandbox: true`. The page gets exactly the bridge of spec §3 and nothing else.
- The page's origin is `app://schatter/`. Navigation to any other origin is refused; http and https links open with `shell.openExternal`; nothing else is opened.
- Microphone and screen are granted to `app://schatter` only (as built, a camera only right after a press, see desktop.md §7).
- No change to the wire protocol except `desktop` in `/api/info` and the feature `desktop`.
- No new runtime dependency in `client/`. In `desktop/`: `electron` and `electron-builder` as devDependencies, nothing else.
- No global key is registered until the user picks one. Push to talk stays window-only (spec §5 stage 1).
- The app never downloads or installs anything by itself.
- Never print a line containing `claim=`; the smoke test's output is piped through `grep -v 'claim='`.
- Commits end with `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`. No push.
- Existing checks stay green: `cargo test -p schatter-server`, `cargo clippy --all-targets`, `pnpm --dir client check`, `node e2e/smoke.mjs` (50 steps).

## Review Focus

1. The window is closed while in a voice call: the call goes on, the tray shows the state, "Quit" really ends the process (no orphan in the background after Quit).
2. A key the desktop refuses or that another program holds: the settings show "This key is taken", the old key stays registered, nothing throws.
3. A server sends `desktop` with a hostile `url` (`javascript:`, another host) or a version that is not `n.n.n`: the client shows no download entry and no notice.
4. `GET /desktop/../schatter.db`, `/desktop/x.AppImage` (wrong name), a symlink in the directory: 404, nothing outside the directory is read.
5. The app is started a second time: the first window comes to the front, no second tray icon.

---

### Task 1: The shell

**Files:**
- Create: `desktop/package.json`, `desktop/main.js`, `desktop/preload.js`, `desktop/check.mjs`, `desktop/.gitignore` (`node_modules`, `dist`)
- Modify: `client/src/lib/protocol.ts` (type of the bridge), `docs/testing.md`

**Interfaces:**
- Produces, in `client/src/lib/protocol.ts`:

```ts
export type DesktopKey = 'mute' | 'deafen';
export interface DesktopBridge {
  version: string;
  setVoiceState(s: 'off' | 'live' | 'muted' | 'deaf'): void;
  setUnread(n: number): void;
  /** Resolves to the names of the keys that could not be registered. */
  setKeys(keys: Record<DesktopKey, string | null>): Promise<DesktopKey[]>;
  notify(n: { title: string; body: string; tag: string; server: string; channel: string }): void;
  onKey(fn: (k: DesktopKey) => void): void;
  onOpen(fn: (o: { server: string; channel: string }) => void): void;
}
declare global { interface Window { schatterDesktop?: DesktopBridge } }
```

- Produces, IPC channel names (main ↔ preload): `voice-state`, `unread`, `keys` (invoke), `notify`, `key`, `open`.
- `desktop/package.json`: `"name": "schatter-desktop"`, `"version": "0.1.0"`, `"main": "main.js"`, `"type": "module"`, scripts `start` (`electron .`), `check` (`node check.mjs`).
- `main.js` reads the client from `process.env.SCHATTER_CLIENT ?? path.join(import.meta.dirname, 'client')` when packaged and `../client/dist` in development.
- `--auto` mode: main runs the checks below itself, prints one line `CHECK <name> ok|FAIL <why>` per check and exits 0 or 1.

- [ ] **Step 1: Write `desktop/check.mjs`.** It spawns `node_modules/.bin/electron . --auto` (with `--ozone-platform=headless` when `process.env.CI`), collects stdout, and exits non-zero unless every one of these lines is present: `CHECK origin ok` (page's `location.origin === 'app://schatter'`), `CHECK bridge ok` (`typeof window.schatterDesktop.setVoiceState === 'function'` and `window.require === undefined`), `CHECK navigation ok` (`location.href = 'https://example.org'` left the origin unchanged), `CHECK csp ok` (the response for `app://schatter/` carries the same `Content-Security-Policy` string as `server/src/web.rs`), `CHECK single ok` (a second `requestSingleInstanceLock` in a child process returns false).
- [ ] **Step 2: Run `pnpm --dir client build && cd desktop && npm install && npm run check`.** Expected: fails, `main.js` missing.
- [ ] **Step 3: Implement `main.js` and `preload.js`.** `protocol.registerSchemesAsPrivileged` for `app` with `standard, secure, supportFetchAPI, stream`; `protocol.handle('app', …)` serving files under the client directory only (resolve, then refuse any path outside it), `index.html` for `/`, CSP header copied as a constant with a comment naming `web.rs`. `will-navigate` and `setWindowOpenHandler` per Global Constraints. `setPermissionRequestHandler` and `setPermissionCheckHandler`: `media`, `display-capture`, `notifications` for `app://schatter` only. `setDisplayMediaRequestHandler` (as built: on Wayland the portal's dialog picks, elsewhere the app's own menu of screens and windows; there is no `useSystemPicker`). `requestSingleInstanceLock`; `second-instance` shows and focuses the window. Preload exposes the bridge with `contextBridge.exposeInMainWorld('schatterDesktop', …)`; methods of later tasks send their IPC message already, main ignores unknown ones until then.
- [ ] **Step 4: Run `npm run check`.** Expected: five `ok` lines, exit 0. Run `pnpm --dir client check`: 0 errors.
- [ ] **Step 5: Add "Desktop app" to `docs/testing.md`:** start with `npm start`, add a server, join voice, share a screen (the system's picker appears).
- [ ] **Step 6: Commit** `desktop: the client in an Electron window`.

### Task 2: Tray, close to tray, voice state

**Files:**
- Create: `desktop/icons.mjs`, `desktop/icons/{off,live,muted,deaf,off-dot,live-dot,muted-dot,deaf-dot}.png`
- Modify: `desktop/main.js`, `desktop/check.mjs`, `client/src/lib/app.svelte.ts`, `docs/testing.md`

**Interfaces:**
- Consumes: `DesktopBridge.setVoiceState`, `setUnread`; IPC `voice-state`, `unread`.
- Produces: in `--auto` mode main prints `TRAY <state> <dot|nodot>` whenever the tray image changes.

- [ ] **Step 1: Extend `check.mjs`:** after load the page calls `schatterDesktop.setVoiceState('muted')` then `setUnread(2)`; require `CHECK tray ok`, printed by main once it has seen `TRAY muted nodot` and then `TRAY muted dot`. Require `CHECK close ok`: after `win.close()` the window is hidden, not destroyed, and `app.quit()` from the tray's Quit path does destroy it.
- [ ] **Step 2: Run `npm run check`.** Expected: `tray` and `close` missing.
- [ ] **Step 3: Write `icons.mjs`** (Node, `node:zlib` only, writes 32×32 RGBA PNGs): a disc, grey `#8a8a8a` (off), green `#5fb760` (live), red `#d9534f` (muted), red with a white horizontal bar (deaf); the `-dot` variants add a white disc top right. Run it, commit the PNGs.
- [ ] **Step 4: Implement in `main.js`:** `Tray` with tooltip "Schatter: not in voice / in voice / muted / deafened"; click toggles the window; menu Show, Mute, Deafen, Leave voice, Quit (Mute and Deafen send `key`; Leave voice sends `key` with `'leave'` — add `'leave'` to what `onKey` may deliver, typed as `DesktopKey | 'leave'`). `close` on the window: `preventDefault` and `hide()` unless quitting; the first time, one `Notification` "Schatter keeps running in the tray. Quit from the tray menu." `Ctrl+Q` and the menu's Quit set the quitting flag.
- [ ] **Step 5: Implement in `app.svelte.ts`:** if `window.schatterDesktop` exists, one `$effect.root` that calls `setVoiceState` from the active voice session (`off` when none, `deaf` when `deafened`, `muted` when `muted`, else `live`) and `setUnread` with `mentionTotal` plus unread direct messages; `onKey` wired to `setMuted(!muted)`, `setDeafened(!deafened)`, and leaving voice.
- [ ] **Step 6: Run `npm run check`, `pnpm --dir client check`, the smoke test.** Expected: all green, 50 steps.
- [ ] **Step 7: `docs/testing.md`:** the four tray states by eye, close and reopen during a call, Quit ends the process (`pgrep -f schatter-desktop` empty).
- [ ] **Step 8: Commit** `desktop: tray icon with the voice state, closing hides the window`.

### Task 3: Global keys

**Files:**
- Modify: `desktop/main.js`, `desktop/check.mjs`, `client/src/lib/settings.svelte.ts`, `client/src/components/SettingsDialog.svelte`, `client/src/lib/app.svelte.ts`, `docs/testing.md`

**Interfaces:**
- Consumes: `DesktopBridge.setKeys`, `onKey`.
- Produces: settings fields `desktopKeys: { mute: string | null; deafen: string | null }`, default both `null`. Values are Electron accelerators (`"Control+Alt+M"`, `"F9"`).

- [ ] **Step 1: Extend `check.mjs`:** `await schatterDesktop.setKeys({mute: 'Control+Alt+F11', deafen: null})` resolves to `[]` and `globalShortcut.isRegistered('Control+Alt+F11')` is true → `CHECK keys ok`; `setKeys({mute: 'not a key', deafen: null})` resolves to `['mute']` and the earlier key is still registered → `CHECK keys-refused ok`; main emits `key` `'mute'` and the page's `onKey` callback receives it → `CHECK key-event ok`.
- [ ] **Step 2: Run.** Expected: three checks missing.
- [ ] **Step 3: Implement `keys` in `main.js`:** for each name, try the new accelerator first (`globalShortcut.register` inside try/catch, false or a throw means refused); only on success unregister the old one. All keys are unregistered on `will-quit`.
- [ ] **Step 4: Settings.** A section "Keys outside the window", rendered only when `window.schatterDesktop` exists, with one capture button per key (reuse the push-to-talk capture pattern at `SettingsDialog.svelte:127`, building an accelerator from the event's modifiers and `code`; a key without a modifier is allowed only for F1–F24) and a "None" button. A refused key shows "This key is taken" and keeps the old value. `app.svelte.ts` calls `setKeys` at start and when the setting changes.
- [ ] **Step 5: Run `npm run check`, `pnpm --dir client check`, smoke.** Expected: green.
- [ ] **Step 6: `docs/testing.md`:** press the mute key while another window has the focus; the tray turns red.
- [ ] **Step 7: Commit** `desktop: keys for mute and deafen that work outside the window`.

### Task 4: Notifications

**Files:**
- Modify: `desktop/main.js`, `desktop/check.mjs`, `client/src/lib/app.svelte.ts`, `client/src/components/SettingsDialog.svelte`

**Interfaces:**
- Consumes: `DesktopBridge.notify`, `onOpen`.

- [ ] **Step 1: Extend `check.mjs`:** the page calls `notify({title:'a', body:'b', tag:'t', server:'https://s.example', channel:'c1'})`; in `--auto` mode main does not show it but treats it as clicked; require `CHECK notify ok` when the page's `onOpen` callback got `{server:'https://s.example', channel:'c1'}` and the window is visible.
- [ ] **Step 2: Run.** Expected: missing.
- [ ] **Step 3: Implement.** Main: `new Notification({title, body})`, on `click` show and focus the window and send `open`; a later notification with the same `tag` replaces the earlier one. `app.svelte.ts` `notify` (line 129): use the bridge when present, the existing code otherwise, with the same level and focus rules; `onOpen` does what `n.onclick` does today. `SettingsDialog.svelte:45`: skip `Notification.requestPermission` in the app.
- [ ] **Step 4: Run all checks.** Expected: green.
- [ ] **Step 5: Commit** `desktop: system notifications that open the channel`.

### Task 5: The server hands the app out

**Files:**
- Create: `server/src/desktop.rs`
- Modify: `server/src/lib.rs`, `server/src/app.rs`, `server/src/proto.rs`, `server/src/web.rs`, `server/tests/protocol.rs`, `client/src/lib/protocol.ts`, `client/src/lib/app.svelte.ts`, `client/src/components/SettingsDialog.svelte`, `docs/ARCHITECTURE.md`

**Interfaces:**
- Produces, Rust:

```rust
pub struct Package { pub file: String, pub sha256: String, pub size: u64 }
pub struct Desktop { pub version: String, pub linux: Option<Package>, pub windows: Option<Package> }
/// Reads `{data_dir}/desktop` once. `None` when there is no package.
pub fn scan(dir: &Path) -> Option<Desktop>;
```

- File names accepted, exactly: `Schatter-<v>.AppImage`, `Schatter-<v>-setup.exe`, `<v>` = `\d+\.\d+\.\d+`. With several versions the highest wins (numeric compare per part); `linux` and `windows` are taken from that version only. Symlinks and directories are ignored.
- `/api/info` gains, only when `scan` found something: `"desktop": {"version": "0.1.0", "linux": {"url": "/desktop/Schatter-0.1.0.AppImage", "sha256": "<64 hex>", "size": 1}, "windows": {…}}`, and `"desktop"` in `features`.
- `GET /desktop/{file}`: 200 with `Content-Type: application/octet-stream`, `Content-Disposition: attachment`, `Content-Length`, streamed, only for a file `scan` listed; anything else is a bare 404.
- Client: `ServerInfo.desktop?: { version: string; linux?: {url, sha256, size}; windows?: {…} }`, and `export function desktopOffer(info: ServerInfo, base: string): { version: string; href: string; sha256: string } | null` in `protocol.ts`, which returns null unless the version matches `^\d+\.\d+\.\d+$`, the url starts with `/desktop/`, the sha256 is 64 hex, and a package exists for `navigator.userAgent`'s system (`Windows` → windows, `Linux` and not `Android` → linux).

- [ ] **Step 1: Write failing tests.** Unit tests in `desktop.rs`: `scan_picks_highest_version` (files for 0.1.0 and 0.10.0 → `0.10.0`), `scan_ignores_other_names` (`evil.exe`, `Schatter-1.0.AppImage`, a symlink named like a package → `None`), `scan_hashes` (a 3-byte file `abc` → `ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`). Protocol tests: `info_lists_desktop_package`, `desktop_download_serves_only_listed` (`/desktop/Schatter-0.1.0.AppImage` → 200 and the bytes; `/desktop/..%2Fschatter.db`, `/desktop/other.AppImage` → 404), `info_without_packages_has_no_desktop`.
- [ ] **Step 2: Run `cargo test -p schatter-server desktop`.** Expected: fail to compile.
- [ ] **Step 3: Implement.** `scan` at start in `App::new`, kept on `App`; hash with the `sha2` crate already used for uploads; the download handler opens the file with `tokio::fs` and streams it the way `download` in `web.rs` does. The route is under the same rate limit as `/api/info`.
- [ ] **Step 4: Run the server tests and clippy.** Expected: pass, 0 warnings.
- [ ] **Step 5: Client.** Add `client/scripts/desktop.check.mjs` in the style of `files.check.mjs`, asserting `desktopOffer` returns null for url `javascript:alert(1)`, url `https://other.example/x`, version `1.0`, sha256 of 63 characters, and the right entry for a valid info. Then: in the browser (no bridge), the settings dialog shows "Get the desktop app" with version, size and SHA-256 for the offer of the server the page was loaded from (`homeBase`, `app.svelte.ts:35`) only. In the app, on each server's info, if `desktop.version` is higher than `schatterDesktop.version`: one dismissible notice "Version x of the app is available from <server name>" with the link (opened by the system browser), remembered per version in the settings so it shows once.
- [ ] **Step 6: Run `node client/scripts/desktop.check.mjs`, `pnpm --dir client check`, smoke.** Expected: green.
- [ ] **Step 7: `docs/ARCHITECTURE.md`:** the `desktop` directory, the info field, and the trust paragraph of spec §12.
- [ ] **Step 8: Commit** `Server hands out the desktop app from data/desktop`.

### Task 6: Packages and the release workflow

**Files:**
- Create: `.github/workflows/release.yml`, `desktop/build.mjs`
- Modify: `desktop/package.json`, `README.md`

**Interfaces:**
- `desktop/package.json` `build` block: `appId: "de.schatter.desktop"`, `productName: "Schatter"`, `files: ["main.js", "preload.js", "icons/*.png", "client/**"]`, `linux.target: "AppImage"`, `win.target: "nsis"`, `artifactName` `Schatter-${version}.${ext}` for Linux and `Schatter-${version}-setup.${ext}` for Windows (the names Task 5 accepts), `publish: null`.
- `desktop/build.mjs`: copies `../client/dist` to `desktop/client`, then runs `electron-builder` for the current platform. Script `dist`: `node build.mjs`.

- [ ] **Step 1: Run `pnpm --dir client build && cd desktop && npm run dist`.** Expected: fails, no script.
- [ ] **Step 2: Implement the build block and `build.mjs`.**
- [ ] **Step 3: Run it.** Expected: `desktop/dist/Schatter-0.1.0.AppImage`. Start it with `SCHATTER_AUTO=1`-equivalent: `./Schatter-0.1.0.AppImage --auto` prints the same `CHECK … ok` lines (the packaged app finds its client).
- [ ] **Step 4: Write `release.yml`.** Trigger `push: tags: ['v*']`. Top-level `permissions: contents: read`. Jobs `linux` (`ubuntu-latest`) and `windows` (`windows-latest`): checkout, setup Node 22 with pnpm via corepack, fail unless `${GITHUB_REF_NAME#v}` equals `desktop/package.json`'s version, `pnpm --dir client install --frozen-lockfile`, `pnpm --dir client build`, `npm ci` and `npm run dist` in `desktop`, on Linux also `xvfb-run npm run check`, upload the package with `actions/upload-artifact`. Job `release` (`needs: [linux, windows]`, `permissions: contents: write`): download both, `sha256sum Schatter-* > SHA256SUMS`, `gh release create "$GITHUB_REF_NAME" --verify-tag --title "$GITHUB_REF_NAME" Schatter-* SHA256SUMS` with `GH_TOKEN: ${{ github.token }}`. Every `uses:` is pinned to a full commit hash with the version in a comment. `desktop/package-lock.json` is committed.
- [ ] **Step 5: Check the workflow's syntax** with `actionlint` if installed, else `python3 -c "import yaml,sys; yaml.safe_load(open('.github/workflows/release.yml'))"`. State in the report that the workflow has not run: it can only run after a push, which is the operator's.
- [ ] **Step 6: `README.md`:** how to cut a release (bump `desktop/package.json`, tag, push the tag), how to verify (`sha256sum -c SHA256SUMS`), and where the operator of a server puts the files.
- [ ] **Step 7: Commit** `Release workflow: Linux and Windows packages with SHA256SUMS`.

---

## Not in this plan

- The hosted server's deploy step (download the release, check the hashes, copy to `data/desktop/`): written into `box/schatter` when the first release exists.
- Global push to talk (spec §5 stage 2), signing, silent updates, macOS.
