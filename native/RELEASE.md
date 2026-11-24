# 0.1.0-rc.1

The first release candidate of the native client. It is here to be tried
on real desktops; what the tests could not reach is listed under "Not
tried", and that list is what stands between this and 0.1.0.

## What it does

- **Getting in.** A form for name, server address and invite (or the
  claim token of a new server, as `claim:TOKEN`); or `--address`,
  `--invite`, `--claim`, `--name`. The identity is made on first start and
  kept; it is the web client's identity file, so one person can use both.
- **The server is its key.** The key a server had on the first visit is
  kept, and a server that answers at that address with another is refused.
- **Text.** Channels, their messages (the newest page, older ones on a
  button), writing. Every message says whether its author signed it; one
  that was not is marked.
- **Voice.** Joining and leaving a voice channel, mute, deafen, who is in
  which channel and who is speaking. Opus, 20 ms frames, in-band error
  correction; a queue of 60 to 200 ms per voice.
- **A voice gate.** By default the microphone is sent only while a voice is
  heard (RNNoise, a small neural network compiled in, together with how far
  the sound stands out of the noise floor), 30 ms late so that words keep
  their start; noise is taken out down to 20 dB, rumble below 100 Hz
  always, and a quiet voice is slowly raised while it speaks. "Sends
  always", the sensitivity and the noise filter are buttons in the voice
  bar and are kept.
- **Screen sharing, both ways.** Watching the screen someone shares, and
  sharing one's own (the whole screen, at most 1280 × 720, ten pictures a
  second). H.264 in both directions.
- **Coming back.** A lost connection is made again by itself, and the
  voice channel is joined again.
- **Pool.** Eight-ball for two, in a panel beside everything else: at one
  window (Ctrl+Shift+P), or with someone else over the server, where an
  admin has switched tables on: invite the channel on screen (Ctrl+Shift+O
  or the button), and whoever has this program joins from the invitation
  (the button under it, or Ctrl+Shift+G). Only shots travel; both programs
  compute the same table and compare its hash after every shot. The game
  is a WebAssembly module run in a box that cannot reach files, the
  network or the identity; the program signs what it sends. Where tables
  are off it says so, and a game under way ends with the reason. The
  balls klack, the cushions thud, a ball dropping in rattles: sounds made
  on this machine and heard only here (Ctrl+Shift+K or the button switches
  them off; deafened, they are silent too).
- **With the web client.** Both in one voice channel hear each other and
  watch each other's screens (`interop.sh`, against Chromium). A browser
  that shares in VP8 is told by the server to change to H.264, and does.

## What it does not do yet

Compared with the web client, in the order people will miss it:

- One server at a time.
- No formatting, replies, reactions, edits, deletions, mentions, files,
  pictures of members, direct messages, notifications, unread marks.
- No moderation or administration (invites, roles, channels, bans).
- No sound of a shared screen, neither sent nor chosen by program. (The
  sound of a screen someone else shares is played.)
- Sharing captures the whole X11 screen: no choice of window or monitor,
  no mouse pointer in the picture, and nothing under Wayland.
- No push to talk, no choice of sound device, no echo cancellation.
  (The voice gate, "when I speak", and noise suppression are there:
  `crates/gate`. They were measured on made-up sound and a speech
  synthesiser, never on a person: see "Not tried".)
- No tray icon and no keys that work in other programs (the GPUI spike has
  both, `spikes/gpui/`).
- At most the newest 2000 messages of a channel can be scrolled back to.
- Games: pool only, for two; no switching tables on or off from here; a
  lost connection or a missed message ends the game (nothing catches up
  yet); someone who joins after the two players watches only from what
  arrives after them, and stops at the first gap; no result posted, no
  clock per turn. The web client has no games.
- Times are shown in UTC.
- Linux only. Nothing here is known to be Linux-only except screen
  capture and the names of the sound system; Windows was not built.
- No package: it is a binary (`native.yml` builds one), not an AppImage or
  installer, and it does not update itself.

## Known to be wrong

- **GPUI 0.2.2 can panic** when a picture is taken out of its atlas before
  the frame that uploaded it reached the graphics card (`blade_atlas.rs`,
  an `unwrap`). Watching a screen replaces a picture many times a second.
  The window now keeps every replaced picture for a few frames before
  letting it go. Before that, 3 of 16 runs of `interop.sh` with a release
  build ended in the panic; after it, none of 6 runs that each stopped
  and started watching 30 times. The cause is in GPUI and is still there.
- **A person who shares a screen from a debug build** sends about half the
  pictures and makes the other side's encoder work harder. Use `--release`.
- **Real Main or High profile H.264 with CABAC** (a hardware encoder) was
  never decoded here: Chromium announces Main and sends constrained
  baseline.

## Not tried

The tests ran where there is no sound card, no graphics card and no
person (`e2e.sh`, `interop.sh`), and the browser's screen in them is a
drawing, not a screen. So:

- **A real sound card.** Capture, playback, a device with another sample
  rate, a device that goes away: the code is there and none of it has run.
  Echo is to be expected with speakers, since nothing cancels it.
- **A real voice, and a real bus.** The voice gate was measured on made-up
  speech and noise and on Flite's machine voices (`crates/gate/tests`). On
  those it keeps fans, hiss, typing and a modelled bus out and lets speech
  through down to about 3 dB under the bus (A-weighted); the hiss that
  begins a word after a pause ("s", "f") is often lost in noise, and in the
  bus a phrase's first 70 to 170 ms. Music opens it a quarter of the time,
  a crowd of voices nearly always. Nobody has listened to it.
- **Silence between words in a long call.** While the gate is closed
  nothing is sent; the frame after a pause is stamped with when it was
  spoken, so the other side sees a pause and not late sound (a test in
  `core/tests/voice.rs` shows it arriving so). How a browser's jitter
  buffer takes many such pauses in an hour's call was not measured.
- **A real graphics card.** Everything was drawn by Vulkan on the CPU.
- **A real desktop.** A compositor, several monitors, a HiDPI screen,
  Wayland (the window should work; sharing will not).
- **Input methods**, and keyboards other than the one `xdotool` types.
- **Long calls.** The longest call in a test is under a minute.
- **A bad network.** Everything ran on one machine without loss.
- **The workflow** `.github/workflows/native.yml` has never run.

`docs/testing.md` → "The native client" is the list to go through by hand.
