# 0.1.0-rc.2

The second release candidate of the native client. Since rc.1 it looks
and works like the web client. It has the web client's themes, its layout
and its words in English and German, and what the web client can do. It
runs on Linux (X11 and Wayland) and is built for Windows. It is here to be
tried on real desktops. What the tests could not reach is under "Not
tried", and that list is what stands between this and 0.1.0.

## What it does

- **The web client's design.** Its eight themes and an accent of one's
  own, its spacing, type and icons. The server rail, the column of
  channels with voice at its foot, the chat, the members. Tone instead of
  lines, and controls that show on hover. The words are the web client's,
  read from `client/src/locales` when it is built. German or English
  follows the desktop or the setting.
- **Several servers.** A rail of servers with their icons, unread marks
  and mentions. Each has a connection of its own, kept and made again by
  itself. Servers are added by address and invite (or claim), and left
  or taken off the list. Each server's key is kept from the first visit.
  One that answers with another key is shown as such, and is trusted
  again only when asked to.
- **Text.** Formatting as on the web (bold, italics, code, code blocks,
  quotes, spoilers, links). Replies, mentions with a list to pick from
  (`@everyone`, `@here` where allowed), reactions with an emoji picker,
  editing (Up in an empty line), deleting, several lines (Shift+Enter).
  Unread marks, days, local times, a draft per channel, and older messages
  as one scrolls. Jumping to a message, and back to the present. Every
  message says whether its author signed it.
- **Files.** Attached to a message (picked or dropped), uploaded in pieces
  that resume. Pictures shown small and opened large, other files
  downloaded. Each file is checked against the hash its author signed.
  Where photos were taken is stripped before they go, if wanted. A file
  browser per channel sorts by name, size, date and uploader. In it files
  are uploaded into a folder, renamed, moved into a folder there is or a
  new one, deleted, and shown in the chat.
- **People.** The members list with roles and who is online, a card for
  each, direct messages (and who may start one), blocking, a picture of
  one's own.
- **Notifications.** On the desktop, per server and channel as on the web
  (all, mentions, nothing), with or without the text. A click opens the
  channel. The window's title counts mentions.
- **Moderation and administration.** Invites (made, listed, revoked),
  roles, time-outs, kicks and bans with reasons, the audit log. Channels
  made, renamed, reordered and deleted, with who may see and do what in
  each (groups and their access). The server's name, icon and who may
  invite.
- **Voice.** Joining and leaving, mute, deafen, who is in which channel
  and who speaks. A volume per person. The microphone and speakers of
  one's choice. Push to talk on a key of one's choice, while the window is
  in front, as in the web client. Tones for joining,
  leaving, muting. A test of the microphone in the settings: its level,
  whether the gate lets it through, and hearing oneself. A call that the
  server closes says why.
- **Echo cancellation**, as a browser does it: WebRTC's AEC3 (the `aec3`
  crate) takes what the speakers play out of the microphone. Echo
  cancellation, noise suppression and the automatic level are switches in
  the settings, on by default, as on the web.
- **A voice gate.** By default the microphone is sent only while a voice
  is heard (RNNoise, a small neural network compiled in, together with how
  far the sound stands out of the noise floor), 30 ms late so that words
  keep their start. Noise is taken out down to 20 dB, rumble below 100 Hz
  always, and a quiet voice is slowly raised while it speaks. "Sends
  always", the sensitivity and the noise filter are in the voice panel and
  are kept.
- **The soundboard.** The server's sounds and one's own (kept on this
  device), played into the call and here. Sounds are added, renamed,
  coloured, given a role that may play them, and taken away.
- **Screen sharing.** The whole screen, a monitor or a window, with or
  without the pointer, at the resolution, rate and bit rate of the web
  client's settings ("text and code" or "games and video"). Under Wayland
  the desktop's own dialog chooses. The screen's sound goes with it: on
  Linux without one's own (PipeWire), on Windows all that is played
  (WASAPI's loopback), as the desktop app does on each. One's own share
  is shown small in the voice panel. Up to four screens are watched at
  once, one large or side by side, full screen. Each shows who watches. A screen's sound has a volume
  and can be muted. H.264 in both directions.
- **The desktop.** A tray icon (show, mute, deafen, leave, quit) that the
  window can be closed into. Keys that mute and deafen while another
  program is in front.
- **Coming back.** A lost connection is made again by itself, and the
  voice channel is joined again.
- **With the web client.** Both in one voice channel hear each other and
  watch each other's screens (`interop.sh`, against Chromium, 20 checks).
- **Packages.** An AppImage, and a Windows installer for the current user
  (`native.yml`).

## What it does not do yet

Nothing the web client does is missing. Where they differ:

- A channel is held 2000 messages at a time: scrolling back past that
  lets the newest go and pages them in again on the way down, where the
  web client keeps all it loaded. Both reach the first message.
- Neither updates itself. As the desktop app does, it says when a server
  it is on hands out a newer release of it (servers list the native
  client's packages beside the desktop app's), and the link opens in the
  browser.

## Known to be wrong

- **GPUI 0.2.2 can panic** when a picture is taken out of its atlas before
  the frame that uploaded it reached the graphics card (`blade_atlas.rs`,
  an `unwrap`). Watching a screen replaces a picture many times a second.
  The window keeps every replaced picture for a few frames before letting
  it go. Before that, 3 of 16 runs of `interop.sh` with a release build
  ended in the panic; after it, none of 6 runs that each stopped and
  started watching 30 times. The cause is in GPUI and is still there.
- **A person who shares a screen from a debug build** sends about half the
  pictures and makes the other side's encoder work harder. Use `--release`.
- **Real Main or High profile H.264 with CABAC** (a hardware encoder) was
  never decoded here: Chromium announces Main and sends constrained
  baseline.

## Not tried

The tests ran on Linux, where there is no sound card, no graphics card
and no person (`e2e.sh`, `interop.sh`), and the browser's screen in them
is a drawing, not a screen. So:

- **Windows at all.** The program is compiled for Windows (and checked by
  clippy for it) and the workflow builds and tests it there when asked.
  Nobody has started it there. The screen capture there (GDI), the
  installer and where things are kept (`%APPDATA%`) were written and never
  run.
- **Wayland's portal.** Reading what PipeWire hands over is tested; asking
  the desktop's portal for a screen was never done, as there was no
  desktop to ask.
- **The sound of a shared screen.** `share-sound.sh` makes a PipeWire
  session and plays a tone into it. In the container it was written in,
  PipeWire moved no sound at all, so it has not passed anywhere yet.
- **The tray, and keys outside the window**, on a real desktop. A click on
  a notification was tested against a stand-in daemon only.
- **The file browser's Upload button** and attaching by the desktop's file
  dialog. The same uploads were tested from the program's network side, and
  a file moved and a folder made from the window.
- **A real sound card.** Capture, playback, a device with another sample
  rate, a device that goes away. The code is there and none of it has run.
- **Echo cancellation in a room.** On made-up sound (noise played and
  coming back 60 ms later at half the level) it takes the echo out by
  65 dB and leaves the near side's sound within 1.3 dB; a call between two
  sides (`e2e.sh`, `interop.sh`) runs with it on. Nobody has spoken into
  it with speakers on.
- **The screen's sound on Windows** (WASAPI's loopback): its rate and
  frames are tested, the loopback never ran.
- **A real voice, and a real bus.** The voice gate was measured on made-up
  speech and noise and on Flite's machine voices (`crates/gate/tests`). On
  those it keeps fans, hiss, typing and a modelled bus out and lets speech
  through down to about 3 dB under the bus (A-weighted). The hiss that
  begins a word after a pause ("s", "f") is often lost in noise, and in
  the bus a phrase's first 70 to 170 ms. Music opens it a quarter of the
  time, a crowd of voices nearly always. Nobody has listened to it.
- **Silence between words in a long call.** While the gate is closed
  nothing is sent. The frame after a pause is stamped with when it was
  spoken, so the other side sees a pause and not late sound (a test in
  `core/tests/voice.rs` shows it arriving so). How a browser's jitter
  buffer takes many such pauses in an hour's call was not measured.
- **A real graphics card.** Everything was drawn by Vulkan on the CPU.
- **A real desktop.** A compositor, several monitors, a HiDPI screen.
- **Input methods**, and keyboards other than the one `xdotool` types.
- **Long calls.** The longest call in a test is under a minute.
- **A bad network.** Everything ran on one machine without loss.
- **The workflow** `.github/workflows/native.yml` has never run, nor have
  the AppImage and the installer it makes been started.

`docs/testing.md` → "The native client" is the list to go through by hand.
