# Verify 05 — privacy in calls (R04-2, R18-1, R13-2)

Adversarial check of README "Fix first" #6. Each finding was taken as
probably wrong until reproduced end to end. Nothing in `server/`,
`client/` or `native/src` was changed; the reproductions are under
`verify/05-call-privacy/`, plus one ignored test each in
`server/tests/rtc.rs` and `native/crates/video/tests/share_target.rs`.

| Finding | Verdict | Severity (review → here) |
| --- | --- | --- |
| R04-2: a member's own `muted` flag is not enforced | **CONFIRMED** (hostile or modified clients only; honest clients are not affected) | medium → **medium** |
| R18-1: `refreshInput` leaves the microphone captured | **CONFIRMED** (window measured at 0.3–10 ms) | medium → **low** |
| R13-2: a saved share target that is gone becomes the whole screen | **CONFIRMED**, and one more flow found | medium → **medium** (keep) |

How it was run (this container, 2026-12-01): `cargo build`,
`pnpm --dir client build`, then `node verify/05-call-privacy/browser.mjs`
(Playwright Chromium with `--use-fake-ui-for-media-stream
--use-fake-device-for-media-stream` and a speech WAV as the microphone,
against a local server). Raw output: `verify/05-call-privacy/browser-run.json`.
The native test ran under `xvfb-run -a -s "-screen 0 1280x720x24"` after
`apt-get install libpipewire-0.3-dev libxcb1-dev xvfb x11-utils xdotool`
(`cargo update` was not run in `native/`).

---

## R04-2 — CONFIRMED (hostile clients only)

### What honest clients do when someone mutes

- **Web client** (`client/src/lib/voice.svelte.ts:887-899`, `applyGate`):
  muting sets `mic.out.enabled = false` and posts `mode: 'closed'` to the
  gate worklet (`client/public/gate-worklet.js:246`: gain target 0). A
  disabled track is still sent by WebRTC, but as silence. While a soundboard
  sound plays, the track stays enabled and only the worklet's gate closes,
  so the microphone part is still zero.
- **Native client** (`native/src/net.rs:2775-2789`, `capture`): muting sets
  `mic_on = false` and stops capture (`set_capture(false)`). In the capture
  callback (`net.rs:2696-2735`) a closed microphone gives no frame. With
  no soundboard sound playing, nothing is encoded and nothing is sent.

### Measured: what Olivia's browser receives of Gus (inbound-rtp, 3 s each)

| Gus's state | packets | bytes | RMS of decoded audio | Olivia's app shows Gus |
| --- | ---: | ---: | ---: | --- |
| speaking | 150 | 9786 | 0.361 | unmuted |
| muted with the button (honest web client) | 15 | 271 | 0.00004 | muted |
| unmuted again | 153 | 9649 | 0.275 | unmuted |
| page sends `voice_state muted:true` itself, microphone left on | **152** | **9551** | **0.261** | **muted, no speaking ring** |

(A first run gave the same within 2 %.) An honest web client that mutes sends Chrome's DTX silence: about 5 packets
per second of 17 bytes, and 10⁴ times quieter than speech. The smoke test's
"muting stops the audio for everyone else" passes for the same reason. A
client that only *says* it is muted is forwarded at full rate and loudness.
Olivia's app shows Gus as muted, and `data-speaking` stays `false`
(`speakingRingShown: 0`): the review's claim that the voice cannot be traced
to a person holds, because the web client hides the ring of a muted person
(`voice.svelte.ts:1810`).

The same result without a browser: `server/tests/rtc.rs`
`a_voice_that_says_it_is_muted_is_not_forwarded`
(`#[ignore = "open: R04-2"]`). Run with `--ignored`, it fails with "Mo is
shown Olivia as muted and got 51 of her voice frames in one second", which
is every frame she sent.

### Severity

The finding stands as **medium**. An honest client of this repository is
not affected, so a person who mutes is not overheard. What is affected is
everyone else in the channel. Any fork, bot or modified page can speak
while every honest client shows it as muted and as not speaking. That
misleads honest clients, which CLAUDE.md forbids ("Do not pass on what would
mislead or break an honest client"). The fix is small and cheap.

### Minimal fix (tried here, then reverted: `verify/05-call-privacy/r04-2-fix.patch`)

Give the engine's `Peer` a `muted` flag, carry it on the command
`voice_set_state` already sends (`Cmd::SetDeafened { session, deafened,
muted }`), and in `propagate` (`server/src/voice.rs:1006`) drop
`Kind::Voice` packets of a muted sender:

```rust
if sender.gagged || (sender.muted && matches!(kind, Kind::Voice)) {
    return;
}
```

With the patch, the new test passes, and so do the other two `rtc.rs`
tests (a share still flows).

**Do not use the review's first option** (`SetGagged { gagged: silenced ||
muted }`). `propagate` drops *all* of a gagged sender's packets, screen
video and screen audio included (`voice.rs:1006`, before `kind` is looked
at). A muted person who shares a screen, which is common, would stop being
seen. That would break honest clients.

Two points to keep with the fix:

- A peer that joins starts with `muted: false` in the engine. Clients send
  `voice_state` after the answer (web: `voice.svelte.ts:921`). If the hub
  still holds `muted` from an earlier connection, send it with the `Join`,
  as `gagged` is sent at `app.rs:1126`.
- The rule should be written in `docs/ARCHITECTURE.md` next to "Two things
  silence someone" (line 677): a muted person's voice is not passed on,
  their screen is.

**Guarding test:** `server/tests/rtc.rs`
`a_voice_that_says_it_is_muted_is_not_forwarded`; remove the `#[ignore]`
with the fix. It also checks that the voice returns after `muted:false`.
`protocol.rs` cannot see media, so a test there is not enough.

---

## R18-1 — CONFIRMED, severity lowered to low

Every audio track that `getUserMedia` handed to the page was recorded by an
init script. After each case, the count of those still `readyState ===
'live'` after leaving gives "leaked here".

| Case | Runs | Leaked a live microphone |
| --- | ---: | ---: |
| plain Leave, no device change | 1 | 0 |
| `refreshInput()` then `leave()` in the same task | 3 | 0 |
| `refreshInput()`, `leave()` after 1–50 ms (10 delays × 3) | 27 | **3** |
| `replaceTrack` held 300 ms, leave inside it | 1 | **1** |
| `replaceTrack` rejects while in the call | 1 | **1** in the call; still live after leaving |

The three leaks came from the timed runs. Each was a run where the leave
came after `replaceTrack` was called and before it settled
(`replaceAt 4.5 / leftAt 4.7 / replacedAt 13.5`, `4.5 / 4.7 / 14.4`,
`4.4 / 4.5 / 13.3` ms). In every run where the leave came before
`replaceTrack` or after it settled, nothing leaked. A leave before
`replaceTrack` is caught by the `wanted()` check after `acquire` and
`buildMic`. The mechanism is the one the review describes:

- `release()` sets `this.stream = null`.
- `replaceTrack` then rejects (the connection is closed), or it resolves
  and `this.stream.getTracks()` throws.
- The `catch` only reports an error, so the new stream is never stopped.

When `replaceTrack` rejects during a call, the person is told "Voice could
not be started". The new capture still runs next to the old one and
outlives the call.

**Why low, not medium:**

- With fake devices on loopback, the window is the duration of
  `replaceTrack`, 0.3–10 ms. With a real device, `acquire` is slower, but
  that part is already guarded. The unguarded window does not grow with
  it.
- A person has to press Leave within milliseconds of changing the input
  device or a processing switch. Or the connection has to drop at that
  exact moment, or `replaceTrack` has to fail.
- What leaks is a local capture. Nothing is sent anywhere, because the peer
  connection is closed.
- It is visible: the browser's or OS's recording indicator stays on.
- In the desktop app it lasts until Quit, which is the remaining concern.

**Minimal fix** (as the review says). Hold `stream` and `mic` in variables
outside the `try`. After `await this.sender?.replaceTrack(...)`, check
`wanted()` again and whether `this.stream` is still there. In that check
and in the `catch`, stop the new stream's tracks and call `closeMic(mic)`
unless they became `this.stream` and `this.mic`. The same pattern belongs
in `start()` and `startTest()`, where `acquire` can succeed after which
`buildMic` throws. That case was not reproduced here.

**Guarding test:** a client unit test with a fake `mediaDevices` and a
`replaceTrack` that resolves, or rejects, after `leave()`: every track
handed out ends `stop()`ped. Its browser form is case (c) of
`verify/05-call-privacy/browser.mjs`, which needs no timing luck.

---

## R13-2 — CONFIRMED

### Reproduced

`native/crates/video/tests/share_target.rs`, two tests marked `#[ignore =
"open: R13-2 …"]`, run under Xvfb (1280×720, one screen, no window
manager):

```
window:4194303: Ok((1280, 720)), screen (1280, 720), targets ["screen"]
monitor:2:      Ok((1280, 720)), screen (1280, 720), targets ["screen"]
test result: FAILED. 0 passed; 2 failed
```

Both keys are missing from `targets()`, and `aim` then `grab` capture the
whole 1280×720 screen. Results over runs:

- Single-threaded runs and three later parallel runs: both tests fail
  every time.
- One early parallel run: the monitor test passed (its first grab returned
  an `Err`). This did not happen again, and the cause was not found.
  Read the tests as "the whole screen comes out", not as a timing result.

`capture_windows.rs:150-156` has the same `.unwrap_or(Target::Screen)`.
That was checked by reading; it was not run (no Windows or Wine here).

### When a saved target is reused, and whether the person is told

- **The target is kept for good.** The target is `prefs.share_target`,
  saved in `settings.json` (`native/src/store.rs:102`). It is set only from
  the menu that opens on a *right* click on the Share button
  (`native/src/ui/dialogs.rs:1045-1075`, `sidebar.rs:647-652`).
- **No new choice is asked for.** A left click on Share
  (`sidebar.rs:654-660`) and the shortcut Ctrl+S (`ui.rs:2519-2524`) send
  `ShareOptions(share_options())` with the saved target and start at once.
  The person is not asked to choose again, so a target chosen last week is
  used today.
- **What the person sees.**
  - Nothing says that the target was not found. The share starts. The
    menu, if opened, shows no entry ticked.
  - The person's own preview in the voice panel (`screens.rs:206`) then
    shows the whole screen. By then, frames are already going to every
    viewer.
  - Compare a window that closes *during* a share: `measure()` fails, and
    the person is told "The screen cannot be shared: the window that was
    shared is gone" (`net.rs:3224-3227`).
- **Flows that reach the fallback.** Window ids from X11 or Win32 are not
  kept across restarts of the program that owns the window. So "pick a
  window once, share it again tomorrow" shares the whole screen by default,
  as do:
  - a monitor that was unplugged;
  - a window that is not in the first 64 of `_NET_CLIENT_LIST`;
  - a window with no `_NET_WM_NAME`.
- **One more flow** (found by reading, not run). The share starts again by
  itself after the voice connection comes back:
  - `want_share` stays true while reconnecting.
  - On `ScreenReady`, a new capture thread runs `aim` again
    (`net.rs:2951-2953`, `3062-3074`).
  - If the shared window closed while the connection was down, the whole
    screen is shared with no press at all.

**Severity: keep medium.** It is not remote or hostile. But it shows the
whole desktop, every monitor, to everyone watching, while the person
believes they are showing one window. That is the outcome "The screen is
the person's" is there to prevent. The code's own comment at
`capture.rs:278` says the fallback is not intended.

**Minimal fix.** `aim` returns `Result<(), String>`. A key that `targets()`
does not list fails the share with "what was chosen to share is not there",
in both `capture.rs` and `capture_windows.rs`. `net.rs:3441` then calls
`fail(why)` as it does for `Capturer::new`. Only `screen`, or an empty key,
means the whole screen. Better still, keep a chosen *window* for the
session only: store the window's title next to its id and compare both. A
monitor may stay saved.

**Guarding test:** `native/crates/video/tests/share_target.rs`. With the
fix, change `first_grab` to treat an `Err` from `aim` as the pass, and
remove the `#[ignore]`. It still needs an X display, like
`the_screen_is_captured`.

---

## Files

- `verify/05-call-privacy/browser.mjs`: R04-2 and R18-1 in Chromium against
  a real server; prints JSON.
- `verify/05-call-privacy/browser-run.json`: the run quoted above.
- `verify/05-call-privacy/r04-2-fix.patch`: the fix tried for R04-2
  (reverted; it is not applied).
- `server/tests/rtc.rs`: `a_voice_that_says_it_is_muted_is_not_forwarded`,
  `#[ignore = "open: R04-2"]`.
- `native/crates/video/tests/share_target.rs`: two tests,
  `#[ignore = "open: R13-2 …"]`.
