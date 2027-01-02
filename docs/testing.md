# Manual tests

What a person still has to try in a browser, because no automated test covers it or because it
cannot be automated (sound, pictures, system notifications). Tick a line when it worked on the
hosted server; write the date and what went wrong under it when it did not.

Automated, and not repeated here (the counts are those of 2026-12-02):

- `cargo test --workspace`. `server/tests/protocol.rs` (173 tests): the rules of the protocol,
  permissions, direct messages, moderation, ephemeral messages, tables and cases, each with a
  client that misbehaves; its `mod fix14` holds the tests for limits, timeouts, budgets and the
  sizes of session descriptions. `expect_no` there waits 300 ms for a frame that must not come,
  and then for the answer to a later request of its own, so that nothing sent before that request
  is missed. `server/tests/rtc.rs` (6): two Rust WebRTC clients talk and share a screen with
  sound through the server, once with marked bytes and once with real Opus and H.264 that are
  decoded and compared with what was sent. The server's own unit tests: 126. In `core/tests` the
  Rust core against the real server (`session.rs`, 11; `voice.rs`, 2), against a server that
  lies and stalls (`hostile.rs`, 45), and against damaged input (`damaged.rs`, 10): there every
  frame read, honest and damaged, is applied to a `State` and every bound the state promises is
  checked, and a frame larger than any server sends is refused or not kept. The core's unit
  tests: 28; `proto`'s: 5.
- `pnpm --dir client test`: the 32 checks in `client/scripts/` that are not part of `check`, in
  the order `client/package.json` runs them, among them `markup` (how a message is formatted), `names`
  (which names are refused and why, as the server does), `files` (file names and what is taken
  out of a photo), `desktop` (the offer of the desktop app, its version rules, and which servers
  it reaches without HTTPS), `gate` (the voice gate with made-up sound), `game` (the game host:
  the modules the client ships, run in Node; import costs, memory and invitations), `changelog`
  (the patch notes), `retry` (trying a server again), `floor` (how small a share for games may
  get), `attention` (what makes the tab and the taskbar blink), `copy` (what copying a message
  gives), `zoom` (enlarging a picture), `inbox` (the bell's list), `cases` and `look` (what a
  server says of cards, cases and items, read as from a server that lies), `hostile` (the
  connection against a server that hands on what people signed in another shape or another
  place), `hostile-server` (the connection against a server that lies, 59 cases, and
  what becomes of a message that did not get through), `verify`
  (signatures by the rule `proto::verify` uses, with the small-order, torsion and non-canonical
  vectors), `keyring` (how the desktop app keeps the key over many starts, with a keyring that is
  late, locked, forgets or answers too late, and a storage that remembers all that was written
  to it; and 300 lives at random from a fixed beginning, more with `LIVES=8000`, each of which may
  end at any write), `colour` (colours a server gives go into styles only as `#rrggbb`) and `commands`
  (what may stand on a bot's button, by the same list as the server's test, and what is listed
  while typing), `layers` and `sizes` (which size of a picture is asked for, and again after the
  server refused, by the same numbers as the core's test). Each is
  `client/scripts/<name>.check.mjs` and runs alone with `node`.
- `pnpm --dir client check` (after `pnpm --dir client install`): the types; no style outside the
  design tokens; each of the nine themes readable with any accent; every text translated, none
  written into markup.
- In `e2e/`, each a real server and Chromium driven by Playwright: `node e2e/smoke.mjs` (119
  steps in two to three browsers, with fake microphone and screen); `node e2e/older.mjs` (14
  steps: the same client against a server that lists only `act` of its features, and one that
  lists none, as older servers would; nothing is offered or asked for that such a server does
  not list, and claiming, inviting, joining, writing, what was read, voice and a shared screen
  still work; then each feature left out of a full list in turn); `node e2e/hostile.mjs` (4
  steps: what a server injects or rewrites and nobody signed is not used, not in a
  notification, the inbox, one's own words, a deletion or another channel's history);
  `node e2e/render.mjs` (5 steps: what a hostile server's colours, links and marks can make the
  page draw); `node e2e/camera.mjs` (20 steps, with Chromium's drawn camera: nobody sees it before the
  question is answered, the still, watching and stopping, a camera beside a screen, a smaller
  size, another codec, how many can be watched, off by leaving, by a moderator and
  with a lost connection, on again with a connection made anew and not in another channel joined
  meanwhile, cameras that are busy, slow or unplugged in the question, the look at it in the settings,
  a window out of sight, a camera exchanged as the call breaks, or in vain, the words of the tray; `--shots DIR` saves pictures of the
  stage with one to nine people); `node e2e/simulcast.mjs` (12 steps, with a relay in the test that
  lets only so many bytes a second through to one viewer: which sizes of a camera and a screen are
  made and who is sent which, a tile that grows, a text that is looked at large and never comes
  small, a line that becomes slow and good again, the choice at the tile, packets
  lost at either end, a slow line at the sender's end, a server that passes on little of a camera,
  and a browser that answers without sizes; it needs a machine with time to spare; `--measure` prints what each size takes and how long a change does, `--shots
  DIR` saves pictures); `node e2e/views.mjs` (3 steps, on two servers: what is
  read when a server is gone to and behind the direct messages, and the list of servers in two
  tabs); `node e2e/voice-local.mjs` (21 steps: microphones and the share's sound stopped
  when a call no longer uses them, voice offers of the wrong type, streams named after no
  member, the key to talk in a text field, one the desktop app says is held and then says
  nothing more of, what is said of another call, and joining again by itself: after a short break,
  after a long one and a long sleep, with the person in the call on another device, after a change of channel nobody heard of, and
  after being thrown out); `node e2e/talk.mjs` (7 steps: the desktop app in a call with a terminal in front; the key to
  talk held there is heard and typed, and let go of with the key, the window, the switch and the
  call; then the same as a Wayland desktop's portal says it; it needs an X display with a window
  manager, `xdotool` and `xterm`); `node e2e/identity.mjs` (10 steps: an identity file under a password goes
  out and comes in at the first start, in the settings and dropped on the window, the page not
  standing still meanwhile; what asks too much or is of a later version is refused; without room to store another identity
  nobody is replaced; a keyring that does not answer is waited for once);
  `node e2e/keyring.mjs` (10 steps: the desktop app with GNOME's real keyring, open, locked,
  gone, set up anew and forgetting with the login; that the computer was started anew is made
  believe, by the number stored beside the sealed key; it needs an X display, `dbus-daemon`, `gnome-keyring-daemon`,
  `gcr-prompter` and `xdotool`); `node e2e/guests.mjs` (15 steps, against a server in guest mode, which the others
  switch off: a guest is shown the lobby and nothing else, by name or in a frame, talks and
  writes there, is offered nothing the server would refuse, and sees everything the moment a
  moderator makes them a member); `node e2e/bots.mjs` (5 steps: only a member the owner marked is
  a robot and offers commands; a press says exactly what is on the button, once and signed; typing
  `/` lists the commands, and choosing one sends nothing); `node e2e/fuse.mjs` (12 steps: ten items
  fused into one: an item picked at the end of the shelf moves nothing, too few, picked by pointer and keyboard, one that another window gave away,
  a refusal that lays everything back, what is shown against what the server sent, skipped, with
  less motion, by the keyboard and with a full crucible, in low windows, by a double click, over a lost connection,
  with cases off; `--shots DIR`); `node e2e/sealed.mjs` (11 steps: a direct
  message on a server from before they were encrypted, on that server made newer, on it gone
  back, and after a lost connection with the page open, when the server calls the conversation a
  channel: what is said in the head, what is marked, what becomes of a message that was on its way
  as the connection went, and that no text, file name or file is in a frame
  or in the server's data directory; `SEALED_SHOTS=DIR` keeps pictures). `node e2e/specimen.mjs DIR` is not a test; see "Appearance". Nor is
  `node e2e/showcase.mjs FILM`, which takes the pictures of the README (`docs/readme`) and of the
  wiki (`docs/wiki/images`) again.
  `node e2e/perf.mjs` notes what the client costs; see "What the client costs".
- In `desktop/`, `npm run check` (see "Desktop app") and, after
  `npx electron-builder --linux dir`, `node check.mjs --packaged`.
- In `native/`, see "The native client" at the end.

The browser tests need Playwright and its Chromium, once: `pnpm --dir e2e install
--frozen-lockfile`, then `pnpm --dir e2e exec playwright install chromium`. `e2e/package.json`
names the version. They also need the client and the server built (`pnpm --dir client build`,
`cargo build`).

## What CI runs

- `.github/workflows/ci.yml`, on every pull request and every push to `main`: `rust` (`cargo
  fmt --check`, clippy with `-D warnings`, `cargo test --workspace --locked`), `msrv` (`cargo
  check --workspace --all-targets --locked` with the Rust `rust-version` names, 1.89),
  `native-lock` (the same tests with `native/Cargo.lock` put in place of the root lock, and a
  check that no crate moved from native's version), `client` (`check` and `test`), `e2e`
  (`smoke.mjs`, `older.mjs`, `identity.mjs` and `sealed.mjs` only) and `docker` (the image builds, runs as 10001:10001, and
  turns healthy over HTTP and over self-signed HTTPS).
- `.github/workflows/audit.yml`, every Monday, by hand, and when a lockfile changes: `cargo
  audit` on `Cargo.lock` and `native/Cargo.lock` (a vulnerability fails it; unsound,
  unmaintained and yanked crates are warnings), `pnpm audit` for `client/` and `e2e/`, `npm
  audit --audit-level=high` for `desktop/`.
- `.github/workflows/release.yml`, on a tag `v*`: all of `ci.yml` first; then on Linux
  `desktop.check.mjs`, the AppImage, `xvfb-run -a npm run check` in `desktop/`, and the AppImage
  started once; on Windows `desktop.check.mjs`, the installer, and the installed app started
  once. A started package must still run after 20 seconds
  (`.github/scripts/packaged-start.mjs`); the packaged app ignores `--auto`, so its own checks
  run only unpacked.
- `.github/workflows/native.yml`, by hand or on a tag `native-v*`: the native block of
  `CLAUDE.md` but `interop.sh` (fmt, clippy, the MSRV 1.95, `cargo test`, `e2e.sh`), a share from
  end to end without a server under Xvfb (`crates/share/tests/share.rs`), and
  `share-sound.sh`, `wayland.sh`, `wayland-share.sh` and `screens.sh`, then the Linux packages
  (tarball, deb, rpm, AppImage), each unpacked and started once (`native/packaging/try-linux.sh`);
  on Windows (on a tag, or when asked) its tests, a window captured the way the program does and
  each way of capturing, the same share from end to end on the runner's desktop (encoded on
  the processor, without sound: the runner has no graphics card and no sound device), the
  program drawing its window, and the installer installed, started, run again over the running
  program and removed. That job first installs the feature "Media Foundation"
  (`Install-WindowsFeature Server-Media-Foundation`; no restart needed, about a minute), without
  which a Windows Server names no H.264 encoder; from then on the system's own encoder is there,
  and with `SCHATTER_MF_MUST_RUN` its absence is a failure. It is run in the place of a graphics
  card's, behind the trial and the checks (`the_systems_encoder_passes_what_a_cards_has_to`, at
  four sizes: pictures in, frames out, a whole picture on request, another bit rate). What a
  card's encoder may do wrong is done by a stand-in on both systems
  (`crates/video/src/card_stand_in.rs`).

Not in CI: `e2e/hostile.mjs`, `render.mjs`, `voice-local.mjs`, `talk.mjs`, `keyring.mjs`, `guests.mjs`, `bots.mjs`, `fuse.mjs`, `camera.mjs` and `simulcast.mjs`; `desktop/check.mjs
--packaged`; `native/interop.sh`; the fuzz and attack crates below.

## What the client costs

`node e2e/perf.mjs` takes one window through the same scenes every time and notes, for each,
what the browser's processes used of a processor core, how often the page was drawn in a second
and what it holds in memory: the window at rest, a person's card open on a picture of every
finish, a card picture of one's own (still and moving), the collection with 200 items, an item
picked, the crucible full and at rest, items being fused one time after another, a case being
opened, and a call in which eight people have their cameras on: their stills,
one live, all eight live in the size of their tiles, and all eight in their large size, which is
what they cost before there were several. (The eight run in a browser of their own that is not
counted.) `--cameras` takes those alone. It runs in headless Chromium, which draws with the processor,
or with `--desktop` in the desktop app from `desktop/` (after `npm ci` there), in a window on
this screen and drawn by the graphics card. `--shots DIR` saves a picture of every scene. It
needs what the other browser tests need, and Linux: the numbers of a process are read from
`/proc`.

Run it after a change to what the client draws or keeps moving (`SkinBand.svelte`, a new
animation, a timer, a picture that plays), once in each of the two. Every run is added as a
line to `docs/perf/runs.jsonl`, with the commit, and printed beside the last run of the same
kind on the same processor; a scene that took half as much again is marked `MORE`. Commit the
line with the change. The numbers are no check, since they differ from machine to machine. What
fails the run is a rule that holds anywhere: a window nobody touches, a card on a picture that
does not move, a crucible that is full and the settings draw nothing again (`RULES` in the script; the mark in the
message box blinks, which is two pictures a second).

`--rest` measures only the window at rest. With `--desktop` and `SCHATTER_CLIENT=DIR` (the
`client/dist` of another build) that works for a client too old to have cards, to set an older
version beside this one.

Not in CI: a runner's numbers say little, and the desktop run needs a screen.

## Fuzzing and attack

The fuzz targets of the December 2026 review live in `fuzz/` (the server), `fuzz-core/` (the
core) and `fuzz-markup/` (markup in both clients: `rust/` for the native client's,
`ts/` for the web client's); `attack/` runs hostile clients against a real release server and
measures what an honest member sees meanwhile. Each is a crate of its own with its own lock,
outside the workspace, so `cargo test --workspace` does not build them. After a change to
`server/`, `core/` or `proto/` they should still build, on stable:

```sh
(cd fuzz && cargo check --locked --all-targets)
(cd fuzz-core && cargo check --locked --all-targets)
(cd fuzz-markup/rust && cargo check --locked --all-targets --features fuzz)
(cd fuzz-native && cargo check --locked --all-targets)
(cd attack && cargo check --locked)
```

Running the fuzz targets needs nightly and cargo-fuzz (`rustup toolchain install nightly`,
`cargo install cargo-fuzz --locked`); `attack/run.sh` builds on stable and takes about 75
minutes for every scenario. Each directory's README says how. libFuzzer leaves a finding under
`artifacts/<target>/`; `fuzz-core/found/`, `fuzz-markup/inputs/` and `native/tests/findings/`
(which `fuzz-native`'s seeds take in) hold what they found, minimised.
`cargo test --release --test repro` in `fuzz-markup/rust` reproduces what the review found in
the native markup, so it fails once that is fixed; it is not a check.

The crowd of broken clients in `protocol.rs` draws from one seed unless `SCHATTER_FUZZ_SEED`
names another, and CI names none; `core/tests/damaged.rs` draws its damage from a fixed seed.

## By hand

**Setup:** two people, or two browser profiles (a private window counts as a second person). "A" is
the owner, "B" a plain member, "C" a third member where one is needed. Reload the page once after
every deploy: an open tab keeps the old client.

Status as of 2026-11-16, server on `9b4f58d`.

## Confirmed by hand

- [x] Reply to a message (2026-11-16)
- [x] Reaction (2026-11-16)
- [x] Edit a message (2026-11-16)
- [x] Direct message (2026-11-16)

## Found by hand, fixed, not yet deployed

- [ ] **Disconnect from voice.** A: member menu of B → "Disconnect from voice". B is out of the
  call, sees "A moderator disconnected you from voice", and stays out until B joins again.
  Before `9601d32` B rejoined by itself at once.

## Voice

Nothing here can be checked by a program on the real server.

- [ ] **Hearing each other.** A and B join the voice channel. Each sees the other's ring light up
  while they speak, and hears them.
- [ ] **Screen share.** A shares a screen. B sees a tile, clicks it, sees the picture. A stops; the
  tile disappears for B. Not confirmed since the fix of 2026-11-15.
- [ ] **Full screen.** The expand button on a watched screen: the whole picture is visible, nothing
  cut off at the bottom. Name and controls lie over the picture and go away about two seconds
  after the pointer stops; so does the pointer.
- [ ] **All screens in full screen.** With two screens watched, the button with two panes puts
  both on the full screen side by side. Escape leaves it.
- [ ] **A screen in a window of its own.** The button with the arrow on a watched screen, for two of
  them: each has a window, and neither is in the app any more. Made tiny, wide and tall, moved to
  another monitor: the picture stays whole. Volume, mute, full screen and stop work in it. Closed, or
  its button with the arrow back: the screen is in the app again. The sharer stops: it closes. Both
  clients; in the web client also in Firefox and in the desktop app.
- [ ] **Camera.** With a real camera, in each client that sends (browser on Linux, Windows and a
  Mac, Firefox, Safari, the desktop app, the native client on Linux and on Windows): A presses the
  camera button, sees themselves as in a mirror, and B sees nothing yet. A turns it on: the
  camera's lamp is on, the button is red, B sees a still within a few seconds and A the right way
  round (hold up some writing) once B clicks it. B clicks again: the still is back. A turns it off:
  the lamp goes out at once and the tile is gone for B. A closes the question instead: the lamp
  goes out as well. The camera unplugged while it is on: A is told, and B's tile goes.
- [ ] **Camera and the end of a call.** With the camera on, and once with the question open: A is
  thrown out of the call, the channel is deleted, A changes to another channel, A's network is
  pulled for ten seconds. The lamp is out each time, and stays out once A is back in a call.
- [ ] **Camera settings while it runs.** With a real camera, in the native client on Linux and on
  Windows and in a browser: resolution, frame rate and camera changed several times quickly, the
  camera turned off and on again at once. It comes back each time, and nothing says it is in use.
- [ ] **Camera taken or refused.** Another program has the camera, or the system or the browser
  refuses it: the question says which, and nothing is sent.
- [ ] **Camera of a phone.** In a phone's browser, held upright and lying: B sees A upright in both.
  The button for the other camera switches from the front to the back one, and only the front one
  is a mirror. The app put in the background: what B sees then, and that it comes back.
- [ ] **Many cameras.** Five people or more with their cameras on, all watched: faces move, voices
  do not break up, and the machine stays usable. With a watched screen as well.
- [ ] **A slow line.** Built 2026-12-27, tried only through a relay on one machine. A shares a
  screen with text; B watches it on a good connection, C on a slow one (a phone's hotspot with a
  bad signal, or a line someone else fills). C's picture becomes smaller instead of freezing and
  says why; B's stays sharp the whole time; C's comes back by itself when the line is good again.
  C chooses "Always large", then "Automatic". Both clients and the Android app, as sharer and
  viewer; the sharer also with an encoder of the graphics card.
- [ ] **Someone else's bad line.** A talks and shows a camera from a phone with a bad signal, B and
  C watch on good connections, a second camera too. A's picture may stutter; nobody but A is told
  that their connection is slow, and the second camera stays as large as it was.
- [ ] **Sizes in other browsers.** A shares a screen and shows a camera from Firefox and from
  Safari, B watches in a large window and C in a small one: both see it. (Whether these browsers
  send more than one size is not known; the voice engine's stats in the browser say it.)
- [ ] **Sharing with several sizes costs little.** A shares a game, B watches it large and C in a
  small tile: the game runs as before C came.
- [ ] **Camera on Android.** In the app, B's still is on the channel's page and the page of the
  call; tapped, B moves, upright. The app shows it in the small window when it is left.
- [ ] **Red dot on the tab.** In a call and not muted, or sharing a screen: the tab's icon has a
  red dot. Muted and not sharing, or out of the call: it is gone.
- [ ] **Screen share with sound.** A shares a browser tab with audio. B hears it.
- [ ] **Voices after the stereo change.** Built 2026-11-18, not deployed. So that the sound of a
  share can be stereo, every voice is now encoded by a stereo-capable Opus at the same 32 kbit/s
  (measured: same bitrate, silence still sends nothing). Nobody has listened to it: A and B talk
  for a minute and say whether voices sound as before, including quiet speech and laughter.
- [ ] **Sharing a game.** Built 2026-11-18, not deployed. A shares a running game with "A game or
  video". B sees it at full size from the first second and moving smoothly; under A's voice
  panel a line says what is sent (about `1080p · 60 fps`), and the settings say with which
  codec and whether the graphics card encodes. Programs measured this with a moving test
  picture, not with a game.
- [ ] **Game sound in stereo.** A shares something with sound on one side only (a video with a
  left-right test). B hears it on that side.
- [ ] **Graphics card.** On a computer whose graphics card encodes H.264 (most do), the settings
  say "H.264 High" or "H.264 Main" and "encoded by the graphics card" while sharing. Until
  2026-11-18 such a share went out as VP8 from the processor without anyone noticing: the
  browser ignored the codec the app asked for. The path was tested with a browser that only
  claims to have such a card; a real one has not been tried. If the picture is wrong (green,
  blocky, frozen), note the graphics card and system.
- [ ] **A viewer who cannot show it.** While A shares in H.264 as above, C watches with Firefox,
  or with a Chromium without H.264. Everyone's picture blinks once and C sees the share; A's
  settings then name another codec.
- [ ] **Bitrate.** Settings → Screen sharing → Bitrate → 2 Mbit/s while sharing: the line under
  the voice panel drops to about 2 Mbit/s within a few seconds, and a viewer on a slow
  connection stops stuttering.
- [ ] **A viewer on a bad connection.** C watches over a link that loses packets (a phone with
  poor reception). C's picture freezes now and then; A's and B's does not get coarser every
  few seconds because of it.
- [ ] **Mute by a moderator.** A: member menu of B → "Mute in voice". Nobody hears B, B cannot
  undo it: B's voice panel says "Muted by a moderator", B's microphone and share buttons are off,
  and a screen B was sharing is gone for everyone. A: "Allow to speak again" → B is heard again.
- [ ] **Voice survives a server restart.** While in a call, the server is deployed. Both are back in
  the call within a few seconds without clicking.
- [ ] **Second device.** B joins voice on a phone while in the call on a desktop. The desktop says
  voice was taken over and does not rejoin.

## Voice gate and microphone test

Built 2026-11-16, not deployed. Reported by hand on 2026-11-16: "background noise like keyboard
is picked up constantly". The gate went by loudness alone, and a key click is as loud as speech.
Since 2026-11-17 (not deployed) it asks a voice detector (RNNoise) and opens only for a voice
that is also louder than the threshold. Programs measured that with recordings (see below);
nobody has heard it yet, so every line here is open again.

- [ ] **The next room.** Built 2027-01-01, not deployed: until then the browser raised every sound
  before the gate saw it. A talks, then somebody talks in the next room or the kitchen while A is
  silent: B hears nothing of it for the first seconds. If the next room goes on for long and A says
  nothing, B hears it after about three seconds of voice, until A speaks: it could be A, leaning
  back. A eats beside the microphone: B hears less of it than before (a smack can still pass for a
  voice). The same on Android and in the native client.
- [ ] **Nobody is cut.** A coughs or laughs, then speaks quietly; A leans back in mid-call; A turns
  the microphone down in the system; A takes another microphone: B hears A again after a few
  seconds at most. A speaks loudly, softly, laughing: B hears every sentence from its start.
- [ ] **Switched in a call.** "Always", "When I speak", push to talk, noise suppression and the
  automatic level, one after the other while A talks: B hears each take effect and no gap worth
  the name (measured: 40 to 50 ms of silence), and A's loudness settles within three seconds.
- [ ] **A quiet microphone.** In the browser, turned down in the system until the bar hardly reaches
  the slider: A is heard after a few seconds of talking, and B hears them about as loud as others.
  Far under the slider parts of it stay out: the words beside the slider say to lower it.
  In the native client and on Android the slider has to be moved.

  What the gate was measured on, 2027-01-02: recorded speech (MS-SNSD, close to the microphone, 8
  speakers, 3 in Chromium), its neighbours, and coughs, laughs and knocks of ESC-50, levels as RMS
  of the active speech in dBFS, -45 dB and 0.3 s. For a person: how much of their speech (10 ms
  within 25 dB of its loudest) was sent. For others: how long the gate was open. "Before" is the
  first version of learning how loud one is, which was not merged. Nobody listened.

  | | native: main | before | now | Chromium: main | before | now |
  | --- | --- | --- | --- | --- | --- | --- |
  | voice at -35 | 98 % | 98 % | 98 % | 99 % | 98 % | 98 % |
  | a cough at -15, then a voice at -45, 30 s | 96 % | 13 % | 96 % | | | |
  | a knock, then the same | 96 % | 49 % | 96 % | | | |
  | a laugh of 5 s, then the same | 96 % | 17 % | 92 % | | | |
  | a "hello" of 2 s at -15, then the same | 96 % | 1 % | 88 % | 97 % | 1 % | 89 % |
  | 15 dB quieter in mid-call, 60 s | 98 % | 96 % | 96 % | | | |
  | 20 dB quieter, 60 s | 96 % | 70 % | 86 % | 98 % | 81 % | 90 % |
  | 25 dB quieter, first 40 s | 95 % | 2 % | 79 % | 97 % | 6 % | 83 % |
  | the same, the 160 s after | 96 % | 84 % | 96 % | 99 % | 91 % | 99 % |
  | microphone turned down from -25 to -50, first 40 s | 61 % | 1 % | 50 % | 97 % | 2 % | 77 % |
  | the same, the 160 s after | 63 % | 5 % | 63 % | 99 % | 15 % | 99 % |
  | microphone at -50, first 20 s / after | 59 / 65 % | 97 / 98 % | 59 / 65 % | 99 / 99 % | 97 / 99 % | 94 / 98 % |
  | microphone at -55, first 20 s / after | 2 / 2 % | 75 / 98 % | 2 / 2 % | 99 / 99 % | 69 / 99 % | 74 / 95 % |
  | somebody else 20 dB quieter, 30 s on end | 80 % | 38 % | 63 % | | | |
  | somebody else 25 dB quieter, 30 s on end | 51 % | 1 % | 38 % | 83 % | 1 % | 63 % |
  | recorded neighbours at -45, one's own voice at -25 | 70 % | 36 % | 50 % | 91 % | 62 % | 70 % |
  | one only listens, neighbours up to -46, 90 s | 6 % | 71 % | 6 % | 91 % | 86 % | 78 % |
  | one only listens, neighbours up to -50, 90 s | 1 % | 56 % | 1 % | 91 % | 76 % | 49 % |
  | eating at -35 after one's own voice | 9 % | 7 % | 7 % | | | |
- [ ] **Level meter.** Settings → Voice → "Test microphone", outside a call. The bar moves with the voice
  and changes colour when the gate opens. The line under it says that only a voice keeps the
  microphone open; if it says the browser cannot tell a voice from noise, the detector did not
  load (note the browser). Closing the settings ends the test (the browser's microphone sign
  goes out).
- [ ] **Typing.** Test running, do not speak, type for a minute as you normally do, with the
  microphone where it normally is. The bar passes the slider with the keys but stays grey, apart
  from short flickers. Count the flickers: measured were about twelve a minute, a quarter of a
  second each. Many more, or the bar staying coloured, is a failure: note keyboard, microphone
  and browser.
- [ ] **Threshold.** Stay quiet and breathe: the bar stays left of the slider, or the slider is
  moved until it does. A voice in the background (a television, someone else in the room) that
  should not be sent is kept out by moving the slider above it. Speak: the bar passes it. The
  setting survives a reload.
- [ ] **Hear myself, typing.** With headphones, tick "Hear what the others hear from me". Type
  without speaking: silence, with now and then one short click. Type while speaking: the typing
  is heard under the voice (the gate cannot remove it there) and stops within half a second
  after the last word.
- [ ] **Hear myself, first sounds.** Say words that begin with a hiss or a puff after a pause:
  "so", "five", "she", "hello", "two", "people". The first sound is there. Measured on
  recordings, about one start in twenty lost more than 20 ms of it, the worst 136 ms; a "t" or
  "p" is the likeliest to go. If it happens with most words, that is a failure.
- [ ] **Hear myself, ends and delay.** The end of a sentence is not cut off (otherwise raise "Keep
  it open after speech"). Your own voice comes back a little late: the gate adds 30 ms.
- [ ] **Whispering.** Whisper a sentence. Expected to fail: on recordings the gate let only about
  half of a whisper through, in pieces. Whoever whispers uses "Always" or push to talk. Say if
  that is not acceptable.
- [ ] **Microphone muted by its own switch.** Mute the headset with its hardware switch during a
  call, wait ten seconds, unmute, speak. No crackling, and the others hear the first word.
- [ ] **In a call.** B hears nothing of A's keyboard between sentences beyond a rare single
  click, and A's ring is only lit while A speaks (it may flicker once when a noise starts).
- [ ] **Other tab.** A switches to another tab or another program and speaks. B hears the first
  word in full. (This is why the gate does not run on a timer.)
- [ ] **Always.** Settings → Voice → Others hear me → "Always": B hears A's background noise all the time again.
- [ ] **Push to talk still holds.** With push to talk, nothing is sent without the key, whatever
  the level.
- [ ] **Changing the microphone during a call.** Pick another device in the settings: the call goes
  on with it, the meter follows.
- [ ] **Firefox, Safari, phone.** The gate works there too, with the line under the level bar
  saying that only a voice keeps the microphone open; on a phone, voice comes back after an
  incoming call or after the screen was locked, and the phone does not get warm from the gate
  (it took 2 % of one desktop processor core).
- [ ] **A headset at another sample rate.** With a Bluetooth headset, or with the sound device set
  to 44.1 kHz: typing is kept out and speech gets through as with the built-in microphone.

What was measured, 2026-11-17, with recordings that are not in this repository:

- Speech: 56 studio recordings of 8 speakers from the EARS dataset (CC BY-NC 4.0,
  `github.com/facebookresearch/ears_dataset`, files `sentences_*` and `rainbow_*` of p001 to p006,
  p010 and p020), high-passed at 100 Hz as a browser does.
- Typing and other noise: the 40 "keyboard typing" clips and six other classes of ESC-50
  (CC BY-NC, `github.com/karolpiczak/ESC-50`) and the 12 "Typing" files of MS-SNSD
  (`github.com/microsoft/MS-SNSD`, 16 kHz).
- Each was played to Chromium as its microphone (`--use-file-for-fake-audio-capture`), with
  noise suppression, echo cancellation and automatic gain on as Schatter asks for them, and what
  `getUserMedia` returned was run through both gates at the shipped settings (-45 dB, 0.3 s).

| through Chromium, default settings | by loudness | with the voice detector |
| --- | --- | --- |
| keyboard clips (ESC-50, 200 s): gate open | 94.2 % of the time | 4.6 %, in 40 short openings; 17 of 40 clips never opened it |
| typing (MS-SNSD, 455 s): gate open | 95.9 % | 6.1 %, in 92 openings |
| speech (32 recordings, 7 min): speech not sent | 0.03 to 0.17 % | 0.60 to 0.65 % |
| speech: starts that lost more than 20 ms | 0 to 1.4 % | 3.7 to 7.6 %; nine in ten lost under 19 ms, the worst 136 ms |

Without the browser's processing the same typing held the new gate open 1 to 2 % of the time:
Chromium's noise suppression makes clicks look more like a voice. Whispered speech lost 44 %.
Other noise, unprocessed, gate open before and after: mouse clicks 63 % and 2 %, breathing 77 %
and 8 %, a vacuum cleaner 98 % and 15 %, a washing machine 98 % and 14 %.
`node client/scripts/gate.measure.mjs` repeats the unprocessed part on any folder of recordings.

## Identity files and the keyring

What a program checked here: GNOME's keyring on a bus of its own with both desktop programs,
DPAPI under Wine for the native client, the file in Chromium and with the Android app's screens
off a phone. What it could not:

- [ ] **A file from each to each.** Export with a password in the browser, the desktop app, the
  native client and on the phone; open each file in the other three, with an umlaut in the
  password, typed on the phone's keyboard as well. It takes a second or two at most, on an old
  phone's browser perhaps more: note how long. Firefox and Safari as well.
- [ ] **A real GNOME login.** Update the desktop app and the native client over an installation
  that is in use: nobody is asked anything, Settings → Profile says that the key waits for a restart
  of the computer, also after logging out and in, and after one that it is sealed; and you are who you were on every server. `Passwords and Keys`
  lists "Schatter: key to your identities".
- [ ] **KDE Plasma** with KWallet, 5 and 6: the same with the native client. The desktop app leaves
  the key as it is and says why; after "Seal it now" and a restart, press it once more, and the
  next start opens it. Does the native client's start ever bring up a question of KWallet's? Without a wallet set up, neither program may
  open its wizard by itself; "Seal it now" may. KeePassXC as the Secret Service: locked, both say
  so and wait.
- [ ] **Logged in without a password** (automatic login): the keyring is locked at the start. The
  system is not asked, and the settings say that it is locked. After "Seal it now" it asks once at
  each start; with "Cancel" the window says what is wrong, and "Try again" asks again. With the
  password you are offered to switch the sealing off: then no start asks any more.
- [ ] **Windows 10 and 11**, both programs: the key is sealed, a restart of the computer and a
  changed password of one's own leave it so. Copy the program's folder to another user: it says
  that the key does not open, and changes nothing.
- [ ] **Autostart** before the keyring is up: the window says so, and "Try again" is enough.
- [ ] **Double click on an identity file** with a password (Linux, Windows): the native client asks
  for it, also while it runs already.
- [ ] **Moving** from a desktop app that sealed its key to the native client: the first start names
  the identity, the exported file is taken, and the servers are there.

## Pictures and member details

Built 2026-11-17, not deployed. Checked by a program with a one-pixel picture.

- [ ] **Own picture.** Settings → Profile → a JPEG from a phone (large). It appears round and
  sharp in the member list, in the chat, in voice and in direct messages, for B too.
- [ ] **GIF.** A small animated GIF moves. One that is too large is refused with a reason, and the
  old picture stays.
- [ ] **Remove.** "Remove" brings the initials back for everyone.
- [ ] **Second device.** The same identity on a phone: the picture is there without setting it again.
- [ ] **Server picture.** Server menu → "Server settings": a wide picture. It heads
  the channel list at the list's full width, in its own shape, and replaces the initials in the
  server rail, for everyone. A click on it folds it away, another brings it back; that is
  remembered after a reload. Only the owner has the menu entry.
- [ ] **Faces.** Someone without a picture shows a face like `*_*` instead of initials. In the
  voice list its mouth moves while they speak and closes when they stop. It is readable at that
  size. Settings → Appearance → the checkbox brings the initials back.
- [ ] **A person's card.** Rest the pointer on a member, on someone in a voice channel and on a
  seat of the voice stage: the card opens after a moment and goes when the pointer leaves it. On
  the author of a message it opens on a click only. A click keeps it until Escape or a click
  elsewhere. Its picture is the same for that person on every device.
- [ ] **A person's menu.** Right click someone (or the last button of their card): what a member
  may not do is not offered. With the keyboard: Enter on a member, Tab to the last button, Enter,
  arrow keys, Escape twice; the focus is back on the member.
- [ ] **Connection details.** In the menu, "Connection details": "Connected for" and "Idle for" are
  right. Leave the keyboard alone for two minutes: "Idle for" counts up for the others. Speaking
  in voice counts as active. On someone in voice: ping, loss and data rates are there and change
  every few seconds. No network address anywhere.

- [ ] **Fusing.** Built 2026-12-27, seen in pictures and films of a machine without a graphics card
  or loudspeakers. Ten items of one tier in the collection → "Fuse…" → pick some by hand, "Fill
  up", "Fuse them", in the browser, the desktop app, the native client and on a phone. The pieces
  fly without a hitch, also with a full shelf and on the slowest computer there is. With the
  sound on: each piece a step higher and never shrill; the air rises and stops with the
  picture; the silence is one; the notes fall on the flash, not beside it. Purple into gold is
  plainly the largest of them, and grey into green is a real strike too. It is dark while it burns
  in a light theme, and nothing flashes more than once. On the phone every piece is felt lightly, the result more, and it
  does not buzz. TalkBack, NVDA and Orca say how many are chosen and what came of it.

## Soundboard

Built 2026-11-17, not deployed. A program played a test tone; nobody has heard it.

- [ ] **A panel, not a dialog.** The note icon opens a small panel beside the voice controls. One
  can click one sound after another. A click anywhere else, the note icon, the cross and Escape
  close it; leaving the call closes it too. On a phone it sits above the voice controls.
- [ ] **Server sound.** As admin, in a call: note icon → "+" under Server → an MP3. It appears for
  everyone. B clicks it: A hears it, B hears it too. A second click stops it at once.
- [ ] **How it sounds.** Music and effects are recognisable, not chopped up or pumping, and
  about as loud as a voice. The volume slider changes it for the others too.
- [ ] **Own sound.** "+" under Mine → a file. It plays the same way, is still there after a
  reload, and is not there in another browser.
- [ ] **The key to talk while writing.** With push to talk on a key that writes (the backtick it
  is at first), hold it in the message box: it writes, and nobody hears you. Click beside the box
  and hold it: they do. With F8 as the key they hear you in both. The same in the native client.
- [ ] **While muted.** Muted, or push to talk with the key up: the sound is heard, the microphone
  is not.
- [ ] **Role.** Edit → a server sound → "Moderators and up": it disappears for a plain member
  without a reload.
- [ ] **Number of own sounds.** As owner: server menu → "Server settings" → members 1. A member with
  two sounds can only play the first; the "+" is gone.
- [ ] **Name and colour.** Edit → click a button → change name and colour, delete.
- [ ] **Too large.** A server sound over 256 KB is refused with a reason.
- [ ] **Deafened.** Deafened, one does not hear one's own sound; the others do.

## Moderation

- [ ] **Timeout.** A times B out for one minute with a reason. B sees the notice with the reason,
  has no input box, is removed from voice. After a minute B can write again without reloading.
- [ ] **Files for an hour.** Attach a file, choose "1 hour" above the box and send. Everyone sees
  until when it is there; an hour later it reads "File expired" and its link gives nothing.
- [ ] **Kick.** A kicks B. B's page says so and does not reconnect. B comes back with a new invite.
- [ ] **Ban with deletion.** A bans B and ticks "delete messages". B's messages vanish for
  everyone. B cannot rejoin, also not with a new invite. A lifts the ban under Moderation → Bans;
  B can join again.
- [ ] **Delete another person's message.** A deletes a message of B. It disappears for B too.
- [ ] **Audit log.** Server menu → Moderation → Log lists every step above with who, whom and the
  reason, each marked as signed.
- [ ] **Moderator role.** A makes B a moderator. B can time out, kick and delete for C, and cannot
  do any of it to A.
- [ ] **Invites.** A creates an invite, sees it under Moderation → Invites, revokes it. The link no
  longer works.

## Channels, groups, access

- [ ] **Private channel.** A creates a channel and limits "view" to B. C does not see the channel,
  B does, with a lock icon. A sees it too, and the dialog says that admins always do.
- [ ] **Group.** A creates a group, puts C in it, gives the group "view" on the private channel.
  The channel appears for C without a reload. A takes C out of the group: it disappears again.
- [ ] **Group in use.** Deleting a group that stands on a channel's list is refused with a reason.
- [ ] **Read-only channel.** A limits "write" to moderators. B sees the messages and a note instead
  of the input box.
- [ ] **Listen only.** A denies B "speak" on the voice channel. B can join and hear, nobody hears B.
  B's voice panel says "May not speak here" and B's microphone and share buttons are off; A sees
  the same on B in the voice list, and A's member menu of B offers "Mute in voice", not "Allow to
  speak again". The automated test covers what is shown in Chromium; never tried by ear.
- [ ] **No sharing.** A denies B "share screen". B's share button is off and says why.
- [ ] **Losing access during a call.** B is in a voice channel; A removes B's "view". B is out of
  the call and the channel is gone from B's list.
- [ ] **Server-wide defaults.** Groups and access → defaults: change who may mention everyone; the
  change holds in a channel that has no list of its own.
- [ ] **Rename, topic, order.** A renames a channel, sets a topic, moves it up and down. B sees
  each change without a reload.

## Messages

- [ ] **Mention.** A writes `@` and picks B. B's channel shows a mention badge, the tab title a
  count. The mention is highlighted for B only.
- [ ] **`@everyone` and `@here`.** A writes each. B gets a mention badge. B, a plain member, writes
  `@everyone`: nobody is pinged. Never tried in a browser.
- [ ] **Read state across devices.** B reads a channel on the desktop. On the phone the channel is
  not marked unread. Reload: still read.
- [ ] **New-messages line.** B is away, A writes three messages. B opens the channel: a line stands
  above the first unread one.
- [ ] **Notification levels.** B sets a channel to "mentions only": a plain message makes no badge
  count, a mention does. Set to "nothing": neither does.
- [ ] **System notification.** B allows notifications, puts the tab in the background. A mentions
  B: the operating system shows a notification; clicking it opens the channel. Never tested.
- [ ] **Formatting.** `**bold**`, `*italic*`, `` `code` ``, a fenced code block, a `> quote`, a
  `||spoiler||`, a link. Each looks right; the spoiler shows its text when pressed; the link
  opens in a new tab. There are no lists: a line that starts with `-` stays as typed.
- [ ] **The line of formats.** The "Formatting" button in the composer opens a line inside it, above the writing,
  and folds it away again; a reload keeps it as it was left. Each button shows what to type.
  Select words, press one: the marks stand around them and the words stay selected; pressed
  again, the marks are gone. Ctrl+Z takes a press back. A draft with marks is shown above the
  line as it will look; plain words are not.
- [ ] **Jump to an old message.** Click the quoted line of a reply whose original is far up. The
  view jumps there and marks it; "jump to present" brings the newest messages back.
- [ ] **Edit by keyboard.** Arrow up in an empty input box opens the last own message for editing;
  Escape leaves it unchanged. The message then says "edited".
- [ ] **Long history.** A channel with more than a hundred messages: scrolling up loads older ones
  without the view jumping.

## Direct messages

- [ ] **Block.** B blocks C. C's messages to B are folded away for B. C only sees "cannot be
  delivered" and is not told why. Unblock: messages arrive again.
- [ ] **Who may write to me.** B switches off "members may start a direct message with me". C
  cannot open a conversation with B; an existing one keeps working.
- [ ] **Hidden from the owner.** B and C write to each other. A, the owner, finds the conversation
  nowhere: not in the list, not in the log.
- [ ] **Encrypted, as said.** B and C write to each other from every pair there is to hand: browser,
  desktop app, native client, phone. Each head says "Encrypted", each message arrives as written, on
  the other devices of both as well. In the browser, and only there, the start of the conversation
  says where the page comes from. On the server, `sqlite3 schatter.db "SELECT content, meta FROM
  messages ORDER BY seq DESC LIMIT 5"` shows base64 and `"enc":1`.
- [ ] **One of them older.** C has a Schatter from before this. The head says "Not encrypted" and why;
  C reads what B writes. C updates: without either doing anything the head says "Encrypted", and what
  was said before is marked "(not encrypted)". C opens the old version once more: it shows base64
  for the new messages, and B still writes encrypted.
- [ ] **The keys.** B and C read the start of each other's key out over the phone, from the card
  behind the head of the conversation, and compare it with their own under Settings, Profile.
- [ ] **A phone asleep.** C's phone lies locked with the app in the background. B's message comes as
  a notification with its text (or without, as the settings say), and never as base64.
- [ ] **A large file, ephemeral.** B sends C nearly 8 MB over a mobile connection. It arrives whole,
  and neither window nor phone stands still while it is encrypted.
- [ ] **Firefox and Safari** were not tried: a conversation, an ephemeral file, a reload.
- [ ] **Archive on two devices.** B is logged in twice (app and browser, or two browsers) and
  archives the conversation with C in one: it moves under "Archived" in both, C notices nothing.
  C writes: it is back in the list in both. On a phone the archive button is on the row without
  pressing anything, and both lists fold and unfold while a conversation in them is open.

## Files

The automated test covers a small picture, a text file and a spoiler. These need a person.

- [ ] **A phone photo.** Send a photo straight from a phone camera. The others see it right side
  up, and its location data is gone: download the original and look at its details. Switch
  "Remove location data from photos" off in Settings → Messages and send another: now the location
  stays. The same for a photo sent with an ephemeral message.
- [ ] **A big file.** Send a file of about 25 MB. The chip shows progress, the send button waits,
  and the others can download it. A file just over the limit is refused with a sentence before
  anything is sent.
- [ ] **Video.** Send a video. It does not load until someone presses play, and dragging the
  slider jumps without downloading all of it first.
- [ ] **Paste and drop.** Paste a screenshot into the message box, and drag a file onto it. Each
  becomes a chip. Neither works in a direct message, which has no paperclip.
- [ ] **A slow line.** Throttle the network, start an upload and remove the chip halfway: the
  upload stops. Add it again and send: it arrives whole.
- [ ] **Phone.** The paperclip opens the phone's file picker, thumbnails fit the screen, and the
  picture viewer closes with a tap outside.

## File browser

The automated test covers renaming, moving a file into a new folder, uploading and deleting. These
need a person.

- [ ] **Many files.** A channel with a few hundred files, in several folders: the list scrolls,
  sorting by each column head works, a second click turns it around, and folders stay on top.
- [ ] **Long names.** A file with a name of 200 characters and one with unusual letters: the row
  stays one line, the full name shows when the pointer rests on it, and rename keeps it intact.
- [ ] **Drop and many at once.** Drag twelve files onto the list: they arrive as two messages in
  the channel, in the folder that was open.
- [ ] **Phone-width screen.** The folders are above the list, the date and sender are left out,
  and the actions menu stays on the screen.
- [ ] **Two moderators.** Both have the browser open. One moves or deletes a file: the other's
  list changes without reloading. A moderator does not get Rename, Move or Delete on a file of
  another moderator or an admin, only Download and Show in chat.
- [ ] **Storage.** An admin sees "used of quota" in the title; a moderator sees none.

## Settings

Built 2026-11-19, not deployed. A program checks the tabs (one page at a time, arrow keys, Home
and End, the tab remembered) and the explained terms (hover, keyboard focus, tap, Escape, tied to
the term by `aria-describedby`, whole inside the window) in Chromium.

- [ ] **Finding things.** Six tabs: Profile, Voice, Screen sharing, Messages, Appearance, About.
  Beside the page on a wide window, three to a row above it on a phone. Every setting that was
  there before is there, and none is in a place one would not look.
- [ ] **Keyboard.** Tab reaches the chosen tab, the arrow keys change it, Tab goes on into the
  page. Focus is always visible.
- [ ] **Screen reader.** The tabs are announced as tabs with "selected"; an explained term reads
  its explanation after its name (Orca, NVDA or VoiceOver). Not done by anyone yet.
- [ ] **Explained terms.** Words with a dotted line under them (the dB value, "Noise
  suppression", "key", "Bitrate", "SHA-256") explain themselves on hover, on focus and on a tap;
  the explanation is never cut off by the dialog, follows the term while the page scrolls, and
  goes away on Escape without closing the settings. On a real phone: a tap opens it, a tap
  elsewhere closes it. A tap on a term inside a checkbox's label does not flip the checkbox.
- [ ] **Join muted.** Voice → "Join voice channels with the microphone muted": joining shows you
  muted to the others at once; unmuting works as always. Off again: you join unmuted.
- [ ] **Notification without the text.** Messages → notifications on, "Show what the message
  says" off: a notification names who wrote and where, and says "New message" instead of the text.
- [ ] **Old settings.** A browser that used the app before this change keeps all its choices.
- [ ] **Desktop app.** "Keys that work in other programs" is at the end of Voice, the graphics
  card switch and the sound of programs under Screen sharing; none of it shows in a browser.

## Appearance

Design: [design/identity.md](design/identity.md). The checks prove contrast; whether it looks
right is for a person. `node e2e/specimen.mjs DIR` saves a picture of every shared part in every
theme, `node e2e/smoke.mjs --shots DIR --theme ID` pictures of the app in one.

- [ ] **Themes.** Settings → Appearance: each of the nine themes changes the whole app at once,
  dialogs and menus included. Nothing is left in the old colours; nothing is unreadable. "Same as
  the system" follows the system's light or dark setting while the app is open.
- [ ] **No flash.** Choose a light theme on a dark system (or the other way round) and reload:
  the page does not show the other theme first.
- [ ] **An accent of one's own.** Tick "An accent colour of my own": nothing changes. Move
  Colour and Strength through their whole range in a dark and in a light theme: the primary
  button, an unread count, a mention, your own reaction and the speaking ring follow, and writing
  on and next to the accent stays readable everywhere. Untick: the theme's accent is back.
- [ ] **Edge controls.** Hover a message: the toolbar sits half on the row's top edge. A message
  with reactions: the chips sit half on its bottom edge, under the writing, and never cover the
  next message. Neither lets the row's edge show through, your own reaction included. Many reactions on a narrow window wrap; only the last line is on the edge. The
  last chip adds a reaction.
- [ ] **Jump to present.** Scroll far up in a long channel: a line above the composer says that
  you are looking at older messages; a click on it brings you back.
- [ ] **Phone.** Appearance works on a phone; the browser's bar takes the theme's colour.
- [ ] **Firefox and Safari.** Themes and an own accent look as in Chromium.
- [ ] **Desktop app.** The window, the launcher and the tab show the new mark (ink ground, moss
  and paper discs). After choosing a light theme and starting the app again, the window is not
  dark (or white) before the page appears.

## The hosted server

- [ ] **Phone.** Join, write, voice and watching a screen share work in a phone browser.
- [ ] **Firefox and Safari.** Voice and screen share work in each; the automated test uses
  Chromium only.
- [ ] **Bad network.** Switch Wi-Fi off and on during a call: voice comes back by itself.

## Desktop app

Build the client first (`pnpm --dir client build`), then in `desktop/`: `npm install`, `npm start`.
`npm run check` is the automated part. First `talk.check.mjs`: the key to talk in other programs,
without a window (which key is meant on a German and an American keyboard, when it counts as held,
what a desktop's portal, or whoever else is on its bus, may say, and a screen that was locked
before it listened; tried by hand under Xvfb with xfce4-screensaver, which it hears, and i3lock,
which says nothing to anyone). Then `keyring.check.mjs`: what
counts as a keyring, and that one which is locked, silent or lying is told apart. Then
`vouch.check.mjs`: when a server's own key is taken for its certificate, against servers that lie
(it makes its certificates with `openssl`). Then it starts the unpacked app with `--auto` and fails unless
each of its 31 checks prints `ok`: origin, bridge, the key sealed and opened again (or why not), the sender of every message to the main
process, permissions, the client rendered, the graphics-card switch being kept, full screen for
the app's own page only, screen-source order, which programs' sound a share links, navigation, the empty window a watched screen is given,
the camera refused, a bounded list of shown notifications, CSP, single instance, tray image, the words of the menus, global keys (taken,
refused, sent, and the rule for them), the way the key to talk is heard, notifications, the taskbar blinking, a certificate only the server's key vouches for, and that one which names two hosts brings nothing of the one to the other, the update, and close
hides. It needs a display (CI gives it one with `xvfb-run -a`). Where Electron's sandbox cannot
start, as on CI's runners and as root, it needs `--no-sandbox`, which `check.mjs` adds when `CI`
is set: there run `CI=1 npm run check`. `node check.mjs --packaged`, after `npx electron-builder
--linux dir`, checks the packaged app instead: its fuses, that it does not run as Node, refuses
remote debugging, takes no switch that would run someone else's code as the app, and loads the
library the key to talk is looked at with from beside its asar; it passes
`--no-sandbox` itself under `CI` or as root. A packaged app ignores `--auto`. The menu of screen sources is a hand check below.

- [ ] **Graphics card on Linux.** Built 2026-11-18 and never started: the program that wrote it
  could not download Electron, so not even `npm run check` has run with it. Settings → Screen
  sharing → "Encode shares on the graphics card", restart the app, share a screen: the settings
  say "encoded by the graphics card" (AMD or Intel graphics with VA-API; `vainfo` lists an H.264
  encoder). With NVIDIA's own driver expect "encoded by the processor" as before. Switch it off
  and restart: back to the processor. If the app does not start or a share is black with the
  switch on, delete `encoding.json` in the app's data directory (next to `look.json`).

- [ ] **Window.** It opens with the "add a server" screen. Add a server, sign in, join voice: the
  microphone works without a permission prompt.
- [ ] **Screen share.** Share a screen. On Linux with Wayland the system's own picker appears. On
  Windows and X11 the app opens a menu at the pointer: screens first, then windows, by name. Pick
  one: the share shows that source for the others. Close the menu without picking: nothing is
  shared. Full screen on a watched share works in the app. In the native client under Wayland,
  stop sharing while the desktop's dialog is open: it closes. Share again: a desktop that
  remembers (GNOME, KDE) does not ask a second time until "Ask me which screen again" in the
  share menu; the desktop's own "stop sharing" ends the share with a message. Sharing a window
  was never tried on a real desktop.
- [ ] **Links.** A link in a message opens in the system browser, not in the app.
- [ ] **Second start.** Starting `npm start` again shows the running window, no second one.
- [ ] **Tray states.** The tray icon is grey outside voice, green in voice, red when muted, red with
  a white bar when deafened; the tooltip says which. (The green and red are new since the icons
  took the interface's colours: check that all four can be told apart on your panel.) Toggle mute and deafen in the app, from the
  tray menu (Mute, Deafen) and Leave voice: icon and app agree. A message that pings you (or a
  direct message) while the window is hidden adds a white dot to the icon; reading it removes it.
- [ ] **Global keys.** In Settings pick a key for Mute (for example `Ctrl+Alt+M`), join voice, give another
  window the focus and press it: the tray turns red. Deafen likewise. A key another program holds
  shows "This key is taken" and the old key keeps working. On a German keyboard pick Ctrl+Alt+Y (the
  key labelled Y): that key, not the one labelled Z, must fire it (unverified).
- [ ] **The key to talk in a game.** Checked here on X11 with a terminal in front and against a
  stand-in for Wayland's portal; never on Windows, KDE or GNOME. In both clients: Settings →
  Voice → Push to talk, F8, "Also while another program is in front". Join voice with a second
  person, put a game in front (once windowed, once full screen) and hold F8: they hear you while
  it is held and not after, and the game still gets the key. Alt+Tab back with it held: you are
  silent until you press it again. Lock the screen with it held: silent. Leave the call and
  press it: nothing. Then a key that writes, on a German keyboard `^` and `Y`: the settings warn of
  it, and it is that key and not its neighbour on an American one.
- [ ] **The same on Windows, a game run as an administrator.** Expect that the key is not heard
  there (Known gaps 31). Say if it is.
- [ ] **The same under Wayland (KDE, GNOME 48 or later).** At the first call the desktop asks for
  the shortcut; the settings then name the key it took. Hold it in a game: you are heard until
  you let go (this is the open question: whether the desktop reports the release at once). Leave
  the call: the key types again in other programs. Join again: it does not ask a second time.
  Refuse it once: the settings say so. On a desktop without the portal (Sway, for one) the switch
  is grey and says why.
- [ ] **Close to tray.** Close the window during a call: the first time a notice says the app
  keeps running; voice goes on. A click on the tray icon (or Show) brings the window back.
- [ ] **Keys reach the desktop (Linux, Wayland).** On start the app writes
  `~/.local/share/applications/schatter-desktop.desktop`; without that file the desktop's portal
  refuses the app ("An app id is required") while Electron still reports the key as registered.
  To see it from outside: `busctl --user monitor | grep -E 'GlobalShortcuts +Member=BindShortcuts|An app id'`
  while setting a key in the settings must print `BindShortcuts` and no error. The desktop may
  ask once to confirm the keys.
- [ ] **Screen share with sound (Linux, PipeWire).** Play music in another program, share a
  screen: a viewer hears the music and does not hear themselves. While sharing, `pactl list short
  sources` lists `schatter_share`; after stopping, and after quitting during a share, it does not.
  Your microphone in other programs stays what it was. A program that starts playing during the
  share is heard within about two seconds. `SCHATTER_TONE=1 node_modules/.bin/electron . --auto`
  in `desktop/` plays a quiet tone as another program and prints the level the app hears, with
  every program picked, none, another one and this one.
- [ ] **Sound by program (Linux, PipeWire).** Built 2026-11-18. Play music in one program and a
  video in another. Share button: under the two kinds, "With sound from" lists both. Untick
  "Every program", tick the music, share: a viewer hears the music and not the video. In the
  settings, while sharing, tick the video and untick the music: the viewer hears the change
  within a second. Nothing ticked: silence. Stop the music program and start it again: it is
  heard again without touching anything. A program run by a program measured all of this with
  two tones (the one not picked was 80 dB or more below the other); nobody has tried it with a
  game, a browser with several tabs (they come as one program), or a game under Proton (its
  name in the list may be odd: note what it says).
- [ ] **Sound from the Windows app.** Built 2026-11-18 and never run: there was no Windows to
  run it on. Share a screen from the Windows app while music plays and others talk: a viewer
  hears the music and does **not** hear the call's voices back. If they do, that is the echo
  this depends on Chromium to prevent: note the Windows version (10 or 11). If the app says
  "Shared without sound", the system said it cannot keep the call out; note the version too.
- [ ] **Sound of one window in Chrome (Windows).** In Chrome, not the app: share a single window
  of a program that plays sound. Chrome's dialog offers that window's sound, and a viewer hears
  that program only. Asked for since 2026-11-18 (`windowAudio`); what Chrome does with it on
  each system has not been looked at.
- [ ] **Louder than 100 %.** In a call, set someone's volume to 200 %: clearly louder, not
  distorted at normal speech; back to 100 % and to 0 %; deafen while at 200 % is silent.
- [ ] **Quit.** Tray menu Quit and `Ctrl+Q` end the app: `pgrep -f 'desktop/node_modules/electron|Schatter-.*AppImage|schatter-desktop'` prints
  nothing (that matches both `npm start` and the AppImage).

## Known and not worth reporting

No notification sound, no button to hand over ownership, channels are reordered with buttons
instead of dragging. On a server from before `listen_only`, a listen-only member other than
yourself still shows the "muted by moderator" icon.

## The native client (`native/`)

Automated: `native/e2e.sh` (the program on a virtual display against a real server and a second
participant: text, voice, mute, the microphone test, watching and sharing a screen and its
sound's volume, a server restart, a second start; then `tests/look.rs`: formatting, replies,
mentions, reactions, editing, settings, a second server, the file browser and the soundboard;
`tests/bots.rs`: a member marked as a bot from its menu, its commands pressed and typed, and what
arrives at the bot; `tests/sealed.rs`: a conversation on a server from before direct messages were
encrypted and on that server made newer, what goes out of the program read at the other end and
looked for in the server's directory, ephemeral with a file, an answer to somebody new after the
connection was lost, and the history after a new start, in German, light and narrow; `tests/camera.rs`: a drawn camera looked at, turned on, seen as a still and
watched, the other's watched and let go of, and off with the call; `tests/keyring.rs`: identities sealed with GNOME's real keyring, and what the
window does where it is locked, gone or set up anew; and a click on a notification against a stand-in daemon) and `native/interop.sh` (the same with
the web client in a browser). Neither has a sound card, a graphics card or a person. Among
`cargo test --workspace` there, the game host's tests in `crates/game/tests/hostile.rs` stop or
refuse modules and messages that break the rules, with no panic and no hang (an import called in a loop is stopped as soon as a plain
loop, what an import costs goes by what it handles, a closed game ends its thread within a call),
and `src/play.rs` that an invitation counts only in its own channel. The share-target tests do
something only with a display: `xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p
schatter-video --test share_target`; without one they say "not run". By hand, on a real
desktop:

- [ ] **It starts.** `cargo run --release` in `native/`: the form appears; name, address and invite
  can be typed, pasted and corrected; Connect goes to the server, a wrong address says why.
- [ ] **Keys alone.** Without the mouse: Tab from the line to write in reaches the channels,
  the servers, the members and the buttons, each ringed in the accent while it has the keys;
  Return or Space presses it. A member's card opened so has the keys, ↑ ↓ move in it, Escape
  closes it. In the settings ↑ ↓ Home End change the page; on Appearance the themes and quick
  picks are reached and chosen, the two sliders move with ← →. Deleting a channel asks, and
  Return answers yes, Escape no. With an input method and a keyboard other than a US one,
  the key chosen for push to talk is the one that then works.
- [ ] **Keys to talk.** Settings → Voice → push to talk, the key button: a modifier on its own
  (Left Ctrl, Right Shift, Alt, Super) is taken as the key and named so; while it is held the
  microphone is sent, and not otherwise. Caps Lock: on X11 and on Windows it is taken, and
  works while the window is in front, also if Caps Lock is on; under Wayland pressing it ends
  the choice without taking it, and the settings say that this desktop tells a program nothing
  of that key. The gate's line on the meter goes to the right end, -10 dB.
- [ ] **A term's explanation.** On Settings → Appearance, Tab to "An accent colour of my
  own": the explanation opens under it, and closes when Tab moves on. Return opens it again and
  it stays until Escape (which leaves the settings open), a click elsewhere or Tab. Near the
  foot of the window it stands above the term. Below 640 points of width the settings' pages
  stand above the page, three to a row.
- [ ] **Attention.** With the window behind another: B joins the voice channel, writes a
  direct message, pokes. The entry in the taskbar asks to be looked at (as the desktop shows
  that) and stops once the window is in front. With "Also notify me when someone reacts"
  on, B's reaction to a message of A's is a notification; a click opens the channel.
- [ ] **Less motion.** Settings → Appearance, "Show less motion": faces stop talking, a
  dialog appears without travelling, liquid metal stands still. Off again: they move.
- [ ] **Sound.** With B in the browser in the same voice channel: each hears the other without
  echo, crackling or a delay that grows. Mute: B hears nothing and sees it. Deafen: nothing is
  heard. Ten minutes: the delay is what it was at the start.
- [ ] **Voice gate, by ear.** With B in the browser and headphones on B's side. "Sends when I
  speak" (the default): A types, a fan runs, music plays quietly — B hears nothing between
  A's sentences beyond a rare short burst, and A's dot lights only while A speaks. A says
  words that start with a hiss after a pause ("so", "five", "she", "two"): the first sound is
  there in a quiet room (measured on a machine voice: nothing lost); in noise it is often
  shortened. The end of a sentence is not cut off; A's voice reaches B 30 ms later than with
  "Sends always". Sensitivity − and +: a soft voice at 0 is kept out, at 10 let in.
  "Noise filter off": the fan is heard under A's voice again. The settings survive a
  restart.
- [ ] **The bus.** The case this was made for: on a bus (or a recording of one played loud
  from speakers next to the microphone), A speaks quietly. B hears A's words, not the roar
  between them; if words are lost, raise the sensitivity and note at which setting they come
  through and whether the roar then comes through too. Measured on a modelled bus and Flite's
  voices: speech about 3 dB under the bus (A-weighted) got through (92 to 99 % of it), the
  first 70 to 170 ms of a phrase did not; 6 dB under it, 73 to 96 %. Nobody has heard it.
- [ ] **Long call with the gate.** Ten minutes with pauses: B's delay of A does not grow (the
  gate sends nothing in pauses, and the browser has to cope with the gaps).
  What the gate was measured on, 2026-11-24 (`cargo test --release -p schatter-gate --
  --nocapture`; made-up sound and Flite's voices, no recordings, nobody listening), against a
  gate by loudness alone (-45 dBFS) on the same sound:

  | default settings | by loudness | this gate |
  | --- | --- | --- |
  | bus -20 dBFS, fan, hiss, typing, each alone: gate open | 99.9 to 100 % | 0 % |
  | music alone: gate open | 100 % | 26 % (not promised) |
  | a crowd of voices alone | 98 % | 98 % (voices: meant to open) |
  | made-up speech 15 dB under the bus unweighted (4 dB A-weighted): speech sent | 100 % | 99.3 % |
  | same: open in the pauses (from 0.75 s after a syllable) | 99.9 % | 0 % |
  | Flite's four voices 3 dB(A) under the bus: speech sent / phrase starts late (median) | 100 % / 0 ms | 92 to 99 % / 68 to 172 ms |
  | Flite's voices in a quiet room: phrase starts late | 6 to 12 ms | 0 ms |
  | hiss before a vowel after a pause, in noise: cut (median) | 0 | 0 to 120 ms of 50 to 120 |
  | noise when sent always and cleaned | — | 13 to 20 dB less |

  Cost 0.15 ms a frame of 20 ms (0.75 % of one core, release), nothing allocated per frame;
  delay 30 ms.
- [ ] **Echo, with speakers.** A and B in a call, A without headphones, speakers loud: B does
  not hear themselves back from A. A and B talk at once: both are heard. Echo cancellation off
  in A's settings: B hears the echo; on again: it is gone within a few seconds.
- [ ] **No microphone, no speakers.** Unplugged or denied: the call works one way and the window
  says what is missing.
- [ ] **Watching.** B shares a screen from the browser (text, then a video): the picture is sharp
  after a second, follows without tearing, and the colours are B's. B stops: the picture goes.
- [ ] **Sharing.** Share from the native client: B sees the whole screen, readable, at the
  rate chosen in the settings. Then one monitor of two, then one window, with and without the
  pointer. Under Wayland the desktop's dialog asks what to share, and B sees that.
  What a picture costs, 2026-12-21 (`cargo test --release -p schatter-video` with `--test speed`
  and `how_long`, and `--example measure -- 1920 1080 30 6000000 scenes`, with and without
  `motion`; made-up pictures; four virtual cores with AVX2, nothing else running;
  milliseconds, mean):

  | | before | now |
  | --- | --- | --- |
  | BGRA to I420, 1920 × 1080 | 3.6 | 1.3 |
  | 3840 × 2160 made 1920 × 1080, and to I420 | 12.9 | 4.4 |
  | encode, 1920 × 1080, scrolling text beside a video | 10.7 | 7.5 |
  | encode, 1920 × 1080, six screens as text and code | — | 10 to 13 |
  | encode, 1920 × 1080, the same as games and video | — | 6 to 13 |
  | a watched screen to pixels, 1920 × 1080 | 4.0 | 0.7 |
  | a watched screen to pixels, 1920 × 1080 drawn at 1280 × 720 | 6.4 | 2.5 |

  Encoded in software: no graphics card was asked, and none was there to ask. A screen that
  does not change is encoded once a second and otherwise only looked at (0.04 ms a look on X11,
  where the server says that nothing was drawn, 1920 × 1080).

  Without a server and without the program, `xvfb-run -a -s "-screen 0 1280x720x24" cargo test
  -p schatter-share --test share` shares a window painted in known colours, decodes the pictures
  and looks for the colours where they were painted: a whole picture comes when asked for; a
  screen that does not change is one picture a second; a new bit rate goes on in the same
  stream, a new size and VP8 begin one; a pause hands on nothing; a target that is not there
  fails the share; stopping ends its thread; a caller that takes nothing loses pictures while
  nothing grows. Without a display each says "not run" and passes, unless
  `SCHATTER_SHARE_MUST_RUN` is set. It does not test the screen's sound (`share-sound.sh` does,
  on Linux; `crates/share/tests/loopback.rs` is for a real Windows with a sound device), the
  portal (`wayland.sh`), a monitor or a graphics card's encoder.
- [ ] **A graphics card's encoder.** Nobody has done this yet, on either system. On a machine
  with an NVIDIA, Intel or AMD card (Linux: Intel or AMD), first run `cargo run --release -p
  schatter-video --example probe` (`schatter-probe.exe`, an artifact of `native.yml`'s Windows
  job) in a terminal and keep what it prints: "graphics card (…), untried" is the card without
  its trial, "as a share encodes" the same with it, with the log lines in between. Then switch
  on Settings → Screen sharing → "Encode shares on the graphics card", start the program from a
  terminal with its log kept (`schatter-native 2> share.log`), share the screen to B in a browser
  and to a second native client, text first, then a video, 1920 × 1080 and the screen's own size,
  for ten minutes each, and resize a shared window. Look for:
  - in the log, once per size: "the graphics card's encoder proved itself at 1920x1080 in N ms
    (its worst block X of 255 from what went in, 32 allowed)", then "the screen is encoded on
    the graphics card (1920x1080)". Note N and X: X near 32 means the bound is too tight for
    that card.
  - or "the screen is encoded on the processor: …" with the reason: a machine without such an
    encoder, or "the graphics card's encoder was left (…)", a card that failed its trial or a
    check: the share goes on, the program says so once, and the reason is what to report, with
    the card and its driver's version.
  - "the graphics card's encoder … is left for the processor: …" in the middle of a share: B
    sees a short pause at worst and then the screen again. Report the reason likewise.
  - B's picture: the right colours (compare a red, a green and a blue patch with the screen),
    sharp text, nothing torn, green or shifted, no rows of something else at the bottom, and
    it follows the screen without falling behind. B joins late, and reloads: the picture is
    there within a second each time.
  - the card's video encoder is at work (the Task Manager's "Video Encode", `intel_gpu_top`,
    `radeontop`), and the program's processor time is lower than with the switch off (it may not
    be for games and video: every frame of a card is still decoded here).
  - stopping the share and sharing again, twenty times: it stops at once each time, and the
    program's threads do not grow.
  What the trial and the checks around every frame cost, 2026-12-20 (`cargo test --release -p
  schatter-video --lib -- --nocapture the_trial_passes what_the_guard`; OpenH264 in the card's
  place, four virtual cores of a Xeon at 2.1 GHz; the copy then was of BGRA, 8 MB at
  1920 × 1080, and is of I420 now, 3 MB):

  | milliseconds | 1280 × 720 | 1920 × 1080 | 2560 × 1440 | 3840 × 2160 |
  | --- | --- | --- | --- | --- |
  | the trial, once per size while the program runs (with the four pictures encoded on the processor) | 54 to 85 | 160 to 208 | 274 to 333 | 687 to 743 |
  | the copy of a picture for the card's thread, every picture | 0.3 | 0.8 to 1.2 | 2.0 to 2.2 | |
  | the check of a frame | 0.01 | 0.01 to 0.03 | 0.02 to 0.03 | |
  | this client's decoder on a frame, from a still screen to one that moves all over | 1.2 to 2.3 | 3.2 to 4.9 | 6.4 to 9.0 | |

  OpenH264's worst block of the trial's pictures is 4 of 255 from what went in, where 32 are
  allowed; a picture that is another, or the one before, is 60 to 110 from it. On a card none of
  this was measured.
- [ ] **The screen's sound.** On Linux with PipeWire, share with sound while a video plays: B
  hears the video and not A's voice twice; A's own soundboard is not in it. Then
  `native/share-sound.sh` on that machine.
- [ ] **The desktop.** The tray icon shows mute and deafen; closing the window keeps it in the
  tray when that is chosen; the keys for mute and deafen work while a game is in front; a
  notification of a mention opens its channel when clicked.
- [ ] **Files.** Attach a photo from a phone by the desktop's file dialog: it shows upright,
  without where it was taken. Upload into a folder from the file browser.
- [ ] **Windows.** Install with the installer from `native.yml`, start it, and go through this
  list there: sound, sharing with the screen's sound, keys outside the window. What is
  kept lands in `%APPDATA%\Schatter\native`. Uninstall.
- [ ] **The AppImage** starts on another distribution than the one it was built on.
- [ ] **Updating.** On a server that offers a newer version with its `.sig`: the notice, Update,
  Restart, and the program is the new version with everything kept, as an AppImage and as
  installed on Windows. Take the `.sig` away and restart the server: no notice.
- [ ] **Guests.** On a server in guest mode, join with an invite: only the lobby and what else is
  open to guests is there, its chat open, and nothing is offered that is then refused. A
  moderator makes the guest a member from their card: the other channels appear at once.
- [ ] **Files of all channels.** As an admin, Files in the server's menu: "All channels" stands
  first, a file sent in any channel appears in it, and a press on its channel goes there.
- [ ] **The deb and the rpm.** `apt install ./schatter-native-…-amd64.deb` on Debian or Ubuntu,
  `dnf install ./schatter-native-…-x86_64.rpm` on Fedora: Schatter is in the desktop's menu with
  its icon, starts from there, its window has the icon in the dock, and the software centre
  shows it with its description. Removing the package leaves no entry behind.
- [ ] **The Windows installer.** Its pages in English and German; the entries in the Start menu
  and on the desktop have the icon; the program's properties show name and version; "Installed
  apps" lists it with version and size and uninstalls it. Run the installer while Schatter
  runs: it asks to quit it first.
- [ ] **Speed.** With a graphics card, a channel of a few thousand messages scrolls without
  stutter while a screen is watched.
- [ ] **Coming back.** Network off for a minute, then on: "Connection lost" shows, then it is
  back, in voice, with the messages written meanwhile.
- [ ] **A second start** goes to the same server as the same person; the identity file imports
  into the web client and the other way round.
