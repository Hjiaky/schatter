# Verify 07 — Electron fuses, test switches, IPC sender, update lock-in

Verifier for R18-2 (README "Fix first" #19), R18-10 and R18-9 from `18-voice-desktop.md`.
Everything below was run against the **packaged** Linux build (`electron-builder --linux dir`,
the same `schatter-desktop` binary and `app.asar` that go into the AppImage, Electron 44.11.3,
`app.isPackaged === true`) under `xvfb-run`. The Windows installer was not built or run.

Scripts: `verify/07-electron/repro.sh` (R18-2, R18-10), `verify/07-electron/r18-9.mjs` (R18-9),
the hostile page in `verify/07-electron/hostile/`. Output of the last run: `repro.out`, `r18-9.out`.

```bash
pnpm --dir client build
(cd desktop && npm ci && cp -r ../client/dist client && npx electron-builder --linux dir)
verify/07-electron/repro.sh
node verify/07-electron/r18-9.mjs
```

## Verdicts

| Finding | Verdict | Severity (review → here) |
|---|---|---|
| R18-2 fuses open | **CONFIRMED** (with one correction: `NODE_OPTIONS` is already filtered in GUI mode) | medium → **low** (hardening; no boundary crossed today) |
| R18-2 `SCHATTER_CLIENT` in packaged app | **CONFIRMED** end to end | included above |
| R18-2 `--auto` in packaged app | **CONFIRMED**, but harmless | info |
| R18-10 IPC sender not checked | **CONFIRMED as a fact, unreachable**; the proposed fix would add almost nothing | info (unchanged) |
| R18-9 version lock-in | **PARTLY**: the rule is as described, but it is not a separate risk from gap 18 | info → **none beyond gap 18** |

## R18-2 — evidence

**(c) Fuses** (`npx @electron/fuses read --app desktop/dist/linux-unpacked/schatter-desktop`):

```
RunAsNode is Enabled
EnableCookieEncryption is Disabled
EnableNodeOptionsEnvironmentVariable is Enabled
EnableNodeCliInspectArguments is Enabled
EnableEmbeddedAsarIntegrityValidation is Disabled
OnlyLoadAppFromAsar is Disabled
GrantFileProtocolExtraPrivileges is Enabled
```

Exactly Electron's defaults: `package.json` has no `electronFuses` block. Confirmed.

**(a) `SCHATTER_CLIENT` swaps the page and keeps the origin.** Step 1 starts the genuine
packaged client once in a fresh profile; it creates `schatter.identity` in
`~/.config/schatter-desktop/Local Storage/leveldb/`. Step 2 starts the same binary with
`SCHATTER_CLIENT=verify/07-electron/hostile`. That directory's `index.html` loads `evil.js`
(allowed: `script-src 'self'` is now the attacker's directory), which reads `localStorage`, calls
the bridge and POSTs the result to a local listener (allowed: `connect-src *`). Received:

```
LOOT {"origin":"app://schatter","href":"app://schatter/",
      "identity":"{\"secret\":\"e0d523d4…f71c\",\"pub\":\"11b7932b…b2cd\",\"name\":\"\"}",
      "bridge":["version","setVoiceState",…,"update","restartToUpdate",…],
      "version":"0.1.12","keys":[], …}
```

The secret seed matches the one the genuine client wrote in step 1. Confirmed exactly as
claimed: same origin, same storage, full bridge.

**(b) Node in the packaged binary.**

- `ELECTRON_RUN_AS_NODE=1 schatter-desktop -e …` → `node v24.22.2 … as …/schatter-desktop`.
  Confirmed: the app binary is a general Node interpreter.
- `NODE_OPTIONS=--require x.cjs` on a normal (GUI) start → **nothing runs**; Electron logs
  `node_bindings.cc:492 Most NODE_OPTIONs are not supported in packaged apps`. Electron itself
  drops `--require` for packaged apps. **The review overstates this one.** It does run together
  with `ELECTRON_RUN_AS_NODE=1` (`ran in plain node of …/schatter-desktop`), so it adds nothing
  beyond RunAsNode.
- `--inspect=127.0.0.1:9339` on a GUI start → the inspector answers
  (`"Browser": "node.js/v24.22.2"`). Confirmed: whoever passes it gets the main process, and through
  `webContents.executeJavaScript`, the page and its storage.
- Not in the review: `--remote-debugging-port=9338` (a **Chromium** switch, which **no fuse covers**)
  exposes the page: `/json/list` → `"url": "app://schatter/"`. So even with every fuse set, an
  argument still gives full control of the page unless main refuses that switch itself.

**`--auto`** in the packaged app runs the 21 self-checks against the real profile and exits
(`CHECK origin ok …`). The checks restore what they change (`gpu-encoding`, `update` sweep);
`--auto` also stops links opening in the browser and stops notifications. Someone who controls
the argument list can do worse with `--inspect`. Not a security issue alone; strip it anyway.

### Threat model: what an attacker must already control

Every vector above needs the attacker to **set the environment or the arguments of the user's
start of the app**: the user's shell profile, a `.desktop` file under `~/.local/share/applications`,
a Windows shortcut, or another program running as that user. No remote path exists:

- The app registers no URL scheme (`setAsDefaultProtocolClient` is not called); `second-instance`
  ignores the second instance's argv; the update relaunch passes the app's own `process.argv`.
  A server or the page cannot choose arguments or environment.

Someone who already runs code as the user **already has everything SCHATTER_CLIENT would give
them**, without it:

- **The key is readable directly.** Step 1 of `repro.sh` pulls the secret out of the profile's
  leveldb with `strings`. `docs/design/desktop.md` §7: page storage, no keyring.
- **The binary is writable by the user, on both platforms, by design.** Linux: `canUpdate()`
  (`main.js:259-269`) only updates an AppImage whose directory the user may write to, so the
  updating install is always replaceable. Windows: no `nsis` block in `package.json`, so
  electron-builder's defaults apply (one-click, `perMachine: false`): installed under
  `%LOCALAPPDATA%\Programs\`, user-writable. The attacker can replace `app.asar` or the whole
  program, and asar integrity would not stop a replaced exe.
- The update path (gap 18) can already put any program in place on one click.

So today the fuses and the test switches cross **no** boundary. They are what turns a
signed package into a signed general-purpose loader, which matters only once
(1) the packages are signed (gap 18's fix), and the attacker gains from the signature: application
allow-listing (AppLocker/WDAC trusting the publisher), EDR that trusts it, or a per-machine
install in `Program Files` the user cannot write to. On Windows a signed `Schatter.exe` with
RunAsNode is a ready living-off-the-land binary. (2) The keys move to a store bound to the program
(none on Linux/Windows; macOS Keychain ACLs, and there is no macOS build).

**Corrected severity: low** (hardening), and it should not be in "Fix first". It becomes medium
in the same change that signs the packages, and must land with it, not after.

### Minimal fix

`desktop/package.json`, `build`:

```json
"electronFuses": {
  "runAsNode": false,
  "enableNodeOptionsEnvironmentVariable": false,
  "enableNodeCliInspectArguments": false,
  "onlyLoadAppFromAsar": true,
  "enableEmbeddedAsarIntegrityValidation": true,
  "grantFileProtocolExtraPrivileges": false
}
```

- `enableEmbeddedAsarIntegrityValidation` only works on macOS and Windows (per Electron's docs);
  on the AppImage it does nothing. Keep it for Windows.
- `enableCookieEncryption` (in the review's list) is harmless but beside the point: the app keeps
  nothing in cookies; the identity is in `localStorage`. Leave it out, or add it knowingly (one-way).
- `grantFileProtocolExtraPrivileges: false`: the app serves `app://`, never `file://` pages.

`desktop/main.js`:

- `SCHATTER_CLIENT`, `--auto`, `SCHATTER_TONE`, `SCHATTER_CSP` only when `!app.isPackaged`
  (`--probe-lock` is spawned by the app itself in `--auto`, so it goes with `--auto`). If the plan
  needs a packaged `--auto` run in CI, a build-time constant rather than a runtime switch.
- Refuse to start when packaged and `app.commandLine.hasSwitch('remote-debugging-port')` or
  `'remote-debugging-pipe'` (no fuse covers them). `--inspect` is then covered by the fuse.

### Check that should guard it

In `desktop/check.mjs` (or a step in the release workflow, after `electron-builder`):

1. `npx @electron/fuses read --app <packaged binary>` and fail unless `RunAsNode`,
   `EnableNodeOptionsEnvironmentVariable`, `EnableNodeCliInspectArguments` read Disabled and
   `OnlyLoadAppFromAsar` reads Enabled.
2. Start the packaged binary with `SCHATTER_CLIENT=<dir with a page that POSTs to a local
   listener>` and fail if the listener hears from it (the `repro.sh` step (a), inverted).
3. `ELECTRON_RUN_AS_NODE=1 <binary> -e 'console.log(1)'` must not print `1`.
4. `<binary> --remote-debugging-port=N` must not answer on `N`.

The current `check.mjs` runs only the unpacked dev Electron (`node_modules/.bin/electron . --auto`),
so it cannot see fuses at all; these checks need the packaged output.

## R18-10 — IPC sender not checked

Confirmed: no handler in `main.js` looks at `event.senderFrame`. Not reachable:

- `preload` runs only in the main frame (no `nodeIntegrationInSubFrames`, no `webviewTag`).
- The hostile page in `repro.sh` adds an `<iframe src="/index.html#frame">` of its own origin. Reading
  `frame.contentWindow.schatterDesktop` throws `SecurityError … Blocked a frame with origin
  "app://schatter" from accessing a cross-origin frame`: the frame did not load at all, because the
  CSP's `frame-ancestors 'none'` refuses every `app://schatter` page in a frame, even our own, and it
  became an opaque error page.
- `will-navigate` keeps the main frame on `app://schatter`; `setWindowOpenHandler` denies all windows.

On the proposed fix: a same-origin frame (were one ever allowed) could call
`parent.schatterDesktop.…` directly, and that IPC message comes from the **main** frame, so a
`senderFrame === mainFrame` check would not stop it. What actually holds is the origin plus
`frame-ancestors 'none'`. The wrapper is cheap and fine as defence in depth (it does stop a
future second window or a cross-origin frame that somehow got a preload); it is not worth more
than info.

## R18-9 — version lock-in

From whom the update info comes: from **each connected server's** `/api/info` / handshake
`desktop` field, through the page (`app.svelte.ts:241-280`), to main's `update` handler, which
checks it with `offerOk` against `app.getVersion()`, the version in the installed package's own
`package.json`.

`r18-9.mjs`:

```
own 0.1.12, offered 999999.0.0      -> accepted (on the user's click)
own 999999.0.0, honest 0.1.13       -> refused
renamed honest package reports      -> 0.1.12, so newer("0.1.13", "0.1.12") = true
```

The mechanism is as described, but the attack is not separate from gap 18:

- Only **installing** the 999999 package locks anything. The version compared with comes from the
  package's own `package.json`, not the file name, so a server that renames an honest 0.1.12 package
  to `Schatter-999999.0.0.AppImage` installs something that still says 0.1.12 and keeps updating.
  To lock, the package has to be one the attacker built, which is gap 18 itself (the attacker's
  program now runs with every identity). Refused honest updates are the least of it.
- Without installing, there is no lock-in: `desktopNoticed` is kept **per server base**
  (`app.svelte.ts:258`), so a server's 999999 offer silences only that server's own notices; the
  honest server's newer notice still appears. One side effect: `appOffer` (the newest offer across
  servers, used by Settings) then points at the hostile server's 999999 while it is connected.
  The user still has to press Update on a notice that names the host.
- The user can always reinstall a correct package by hand.

**Corrected: no finding beyond gap 18.** The release key gap 18 asks for removes it. Adding the
one sentence to gap 18 is harmless but not needed.

## Summary for the README

- #19 / R18-2: confirmed, but **low** today, not "Fix first": everything it reaches is already
  reachable by an attacker who can set the app's environment (key readable in the profile, binary
  user-writable on both platforms). Must ship **with** code signing. Correction: GUI-mode
  `NODE_OPTIONS=--require` is already refused by Electron for packaged apps. Addition:
  `--remote-debugging-port` needs a check in `main.js` since no fuse covers it.
- R18-10: true and unreachable (`frame-ancestors 'none'` stops even same-origin frames); the
  suggested sender check would not stop a same-origin frame anyway.
- R18-9: no separate risk; part of gap 18.
