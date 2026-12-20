# 0.1.0

The first release of the native client: 0.1.0-rc.2, below, with what a
review of the whole repository found fixed (PipeWire 0.9, so it builds
against PipeWire 1.5 and later; an exported identity readable only by its
owner; notifications that show text and never markup; a ceiling of its own
for downloads; an imported name checked; a late failure of an old share
ending no newer one; its Start menu entry apart from the Electron app's).
The list under "Not tried" still holds.

## 0.1.0-rc.2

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
  itself. Servers are added by address or by invite link (or the link with a
  claim), in one field as on the web, and left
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
- **Ephemeral messages.** Text and files (8 MB in all) to whoever is
  connected now and may see the channel, in conversations too; kept by
  nobody, here only in memory, and gone when the time the sender chose
  runs out, when dismissed, or when the program ends. Ctrl+E or the timer
  in the line to write in. Files arrive in pieces and are checked against
  the hashes their sender signed; they are written to disk only where they
  are saved. Notifications for them never carry their text.
- **People.** The members list with roles and who is online, a card for
  each, direct messages (and who may start one), blocking, a picture of
  one's own. A poke from the card asks someone for their attention, with
  a line of why; one that arrives knocks twice, stands at the top of the
  window until dismissed and, with the window in the background, is a
  notification (where the server has pokes; at most four shown per server,
  and one sound and notification every two seconds).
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
  client's settings ("text and code" or "games and video"); which of them,
  the pointer and the sound are chosen with a right click on the Share
  button. Under Wayland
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
- **Schrottdrift.** Artillery, turn by turn, for two to eight, each with
  a team of machines on floating islands of scrap that break
  (`../games/schrottdrift/README.md`): picked in the Games button's list,
  with how many play, and then at one window or with the channel as pool
  is. It starts once as many sit down as it was invited for. Its words
  come in the window's language.
- **Pool.** Eight-ball for two, above the messages where a watched screen stands, all of
  it behind the Games button in the channel's header: at one window
  (Ctrl+Shift+P), or with someone else over the server, where an admin has
  switched tables on (from the same button, or the server's settings):
  invite the channel on screen (Ctrl+Shift+O), and whoever has this program
  joins from the invitation (the button under it, the Games button, or
  Ctrl+Shift+G). Only shots travel; both programs
  compute the same table and compare its hash after every shot. The game
  is a WebAssembly module run in a box that cannot reach files, the
  network or the identity; the program signs what it sends. Where tables
  are off it says so, and a game under way ends with the reason. The
  balls klack, the cushions thud, a ball dropping in rattles: sounds made
  on this machine and heard only here (Ctrl+Shift+K or the button switches
  them off; deafened, they are silent too).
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
- Games: pool and Schrottdrift; a
  lost connection or a missed message ends the game (nothing catches up
  yet); someone who joins after the players watches only from what
  arrives after them, and stops at the first gap; no result posted; pool
  has no clock per turn, and Schrottdrift's is the players' own. The web client plays the same pool at the same tables,
  and switches them on and off.

## Known to be wrong

- **The window is drawn with Rune, which is not released.** It is taken
  at one commit (`Cargo.toml`), and Rune takes no pull requests: what is
  wrong in it is reported there or worked around here. The window was
  rewritten from GPUI to it after 0.1.0; `e2e.sh` and `interop.sh` pass on
  it, on a virtual X display with Vulkan on the CPU, and nothing else was
  tried (see "Not tried" and the lines below).
- **A person who shares a screen from a debug build** sends about half the
  pictures and makes the other side's encoder work harder. Use `--release`.
- **Real Main or High profile H.264 with CABAC** (a hardware encoder) was
  never decoded here: Chromium announces Main and sends constrained
  baseline.
- **A graphics card's encoder (Windows) has still never met a graphics
  card.** The first time `crates/video/src/encoder_mf.rs` meets a real
  driver is on someone's machine. What now stands between that driver
  and the person watching (`crates/video/src/card.rs`, `held.rs`):
  - it runs on a thread of its own, waited for 3 s to be made and 1 s a
    picture;
  - before it encodes a size for the first time while the program runs,
    it is tried with made-up pictures, and this client's decoder has to
    show them (which delays the first picture of a share by the trial:
    0.2 s at 1920 x 1080 and 0.75 s at 3840 x 2160 with OpenH264 in the
    card's place, unknown on a card);
  - every frame is held to the stream this client sends, its sequence
    parameter set written again here (constrained baseline, a level for
    the size, BT.601), and decoded by this client's decoder before it
    goes out;
  - a card that fails any of that, hands back no frame for 5 pictures
    in a row, or no whole picture within 10 frames of being asked, is
    left for OpenH264 from that picture on, with a whole picture, and is
    not asked again until the program is started anew.

  What that does not catch: a card that passes its trial and later
  hands back a valid stream of something that is not the screen (only
  the trial compares pictures). And what it costs: the copy and the
  decoding of every frame (4 to 6 ms at 1920 x 1080 on four cores of a
  Xeon at 2.1 GHz; `docs/testing.md` has the table), so
  that a card saves the processor time for text and code and hardly any
  for games and video. That price is paid until cards have been seen to
  work; then decoding every frame can go.
- **A card that writes another profile than baseline is not used.**
  Media Foundation is asked for constrained baseline; a card that writes
  Main or High all the same (some may) is left at its trial, although
  browsers and this client's decoder would likely take its stream: it is
  not what the call offers, and it was never decoded here.

## How it was tried

On Linux, with the real system services and no person:

- `e2e.sh`: the program on a virtual X display against a real server and a
  second participant. It covers text, voice both ways, the microphone test,
  echo and gain switches, mute from a key while another program is in
  front, screens watched (with their sound's volume) and shared, the
  server going away, and a second start. `look.rs` goes through the
  window: formatting, replies, reactions, settings, a second server, an
  update offered, the file browser and the soundboard. The tray is
  registered with a stand-in StatusNotifierWatcher on D-Bus, its menu read
  and clicked. A notification is clicked through a stand-in daemon.
- `interop.sh`: the same with the web client in Chromium (20 checks).
- A long call on a bad network (`SCHATTER_E2E_ROUGH_MINUTES`). The other
  side loses one frame in ten and sends the rest up to 100 ms late, in
  bursts. Over ten minutes the program played her at every one of 541
  reports of her level, and sent its own voice every second.
- `screens.sh`: Xorg on its dummy driver, with real RandR.
  - Cut into two monitors, sharing offers both and captures each at its
    size and place.
  - At twice the scale the program's form is drawn twice as large (its
    button covers 4.02 times the pixels).
- `share-sound.sh`, in a real PipeWire session:
  - another program's tone comes out of the share's sink;
  - the whole program shares its screen with that sound, and the other
    participant hears it as a clean tone;
  - in a "room" whose speakers play into the microphone, through ALSA as a
    sound card is, echo cancellation brings the echo from -22 to -48 dBFS
    and keeps a voice in the room at -9 dBFS.
- `wayland.sh`:
  - the program asks the real `xdg-desktop-portal` for a screen and reads
    the PipeWire stream it is handed, every pixel as sent. A stand-in takes
    the compositor's place, since a compositor needs a GPU to hand the
    portal a screen.
  - its window is drawn as a native Wayland client (no X) into a headless
    Sway, read back with grim.
- A stand-in for a graphics card's encoder, since no machine here has a
  card (`crates/video/src/stand_in.rs`, among `cargo test`, on Linux,
  under Wine and on GitHub's Windows machine): OpenH264 behind the place
  a card's encoder has, told what to do wrong. It fails when it is made,
  at its first picture, in the middle of a stream; says nothing for
  ever, for a while, or does not come back from a call; panics; hands
  back bytes that are no H.264, frames cut off, a frame too large, a
  stream of another size, of Main or High profile, whole pictures
  without parameter sets, never a whole picture when asked, and a
  correct stream of another picture. Each time someone watching with
  this client's decoder is shown only pictures that went in, is at most
  5 pictures without a new one, and the stand-in is not asked again. One
  that works, is two pictures late or leaves a few out is used and not
  left.
- Media Foundation's own H.264 encoder, which needs no graphics card, in
  the place of a card's on GitHub's Windows machine (the Windows job of
  `native.yml`, Windows Server 2025, 2026-12-20; the feature "Media
  Foundation" installs there without a restart). At 1280 x 720,
  1920 x 1080, 1366 x 768 and 322 x 182 it passed its trial (its worst
  block 2 to 3 of 255 from what went in, where 32 are allowed), handed
  back 60 frames for 60 pictures, a whole picture first and when asked,
  fewer bytes once a lower bit rate was asked for (at 1280 x 720, 16 kB
  a frame at 4 Mbit/s and 9 kB after 1 Mbit/s was asked for), and this
  client's decoder showed what went in, every frame. That is Media
  Foundation's path run against a real encoder for the first time, as
  far as an encoder goes that answers at once and is no driver. The
  build is one for debugging, so its times say nothing.
- `windows.sh`: the Windows build under Wine.
  - Every crate's tests and the program's own pass.
  - GDI captures a painted window as the whole screen and as that window.
  - The sound devices through WASAPI, in the PipeWire room, have the echo
    taken out.

## Not tried

- **On a real desktop, by a person:** a GPU (everything was drawn by
  Vulkan on the CPU), a compositor's own screen-cast backend (it needs a
  GPU), input methods, and keyboards other than the one `xdotool` types.
- **Windows itself.** The window as Rune draws it was not built for
  Windows nor started under Wine since the rewrite (the GPUI window was
  not drawn there). The
  screen's sound (WASAPI's loopback) is refused by Wine; `crates/share/tests/loopback.rs`
  is for a real Windows. The Windows CI job is written to do the rest on a
  real Windows: start the program and read its window back, then install
  with the installer, start the installed program and uninstall.
- **The screen from the graphics card, on Windows, beyond one monitor.**
  Desktop Duplication (`crates/video/src/capture_dxgi.rs`) ran on GitHub's
  Windows machine (the Windows job of `native.yml`, 2026-12-15): one
  monitor of 1024 x 768 on a graphics card made of software, where it read
  the painted window as the whole screen and alone. Not seen: a real
  card, several monitors, one taken away or changed in size while
  shared, the secure desktop coming and going, the pointer drawn into
  it, and how long a look takes (the job builds for debugging). Under
  Wine there is no duplication and GDI reads the screen, which
  `windows.sh` tries.
- **A graphics card's encoder, on Windows.** `crates/video/src/encoder_mf.rs`
  never ran on a card: neither this machine nor GitHub's have one, and
  none was rented. Everything a card's encoder and the system's own
  share (the types, the pictures in, the frames out, a whole picture on
  request, another bit rate) runs in CI with the system's encoder, as it
  is and behind the trial and the checks (see "How it was tried"). What
  only a card's does was never run: saying on its own time when it wants
  a picture and has a frame (the waits for that have ends, which no test
  reaches), and being a driver. Not seen either: what profile, level and
  parameter sets a card really writes, whether its stream passes the
  check (a card that works and is left for a reason that should not
  count is a loss of speed, and would show in the log), how long its
  trial takes, and whether it is faster at all once every frame is
  decoded here. The pictures still go to the card from memory, not from
  the captured texture. On Linux nothing asks a graphics card yet.
  `docs/testing.md` says what to look for on a machine that has one.
- **The other crates' tests on Windows.** In that job the tests of
  `schatter-audio`, of `schatter-game` (`hostile`, `pool`,
  `schrottdrift`) and of the program itself ended in an access violation
  (0xc0000005), in its first run ever and so before anything here was
  changed for it. Nobody has looked into why.
- **A real room and a real voice.** The echo canceller and the voice gate
  ran on sound played by programs, not on a person with speakers and a
  microphone. The gate was measured on made-up speech and noise and on
  Flite's machine voices (`crates/gate/tests`). On those it keeps fans,
  hiss, typing and a modelled bus out, and lets speech through down to
  about 3 dB under the bus (A-weighted). The hiss that begins a word after
  a pause ("s", "f") is often lost in noise, and in the bus a phrase's
  first 70 to 170 ms. Music opens it a quarter of the time, a crowd of
  voices nearly always.
- **Silence between words in a long call.** While the gate is closed
  nothing is sent. The frame after a pause is stamped with when it was
  spoken (`core/tests/voice.rs`). How a browser's jitter buffer takes many
  such pauses in an hour's call was not measured.
- **A bad network both ways.** The loss and lateness were made on the
  other side's way in; the program's own sending only ran without loss.
- **The workflow** `.github/workflows/native.yml` has never run: GitHub
  starts it by hand only once it is on the default branch, or with a tag
  `native-v0.1.0-rc.2`. Everything it runs on Linux ran here; its Windows
  job has not run anywhere.

`docs/testing.md` → "The native client" is the list to go through by hand.
