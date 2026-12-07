# Not released yet

- **Moving from the desktop app.** The first start takes over what the
  desktop app left on this machine: the identity, the servers with their
  keys, the settings that mean the same here, and one's picture, read
  from its folder and never written there. What cannot be read is said,
  with the way by hand (export there, import here). One's own sounds of
  the soundboard are not taken. Tried against folders Electron 44 wrote,
  and the same damaged at random; not against a desktop app a person used.
- **It updates itself**, as the desktop app does, on the person's word: an
  AppImage in a folder it may write to, and a copy the Windows installer
  put in place. The package is checked for its size and SHA-256 (as the
  desktop app checks), for being a program of this system, and on Linux
  for the version it says it is, so that no older release comes under a
  newer number. Tried against a local server that lies (another body,
  too short, without end, too long, silent, redirecting, older). The
  Windows half has not run anywhere: the installer it runs (`/S
  --updated`, which waits for the program to end and starts it again)
  was not built here.
- **The patch notes** (`CHANGELOG.md`), under Settings → About as in the
  web client, and offered once after an update.
- **Shares encoded by the graphics card** (Linux, VA-API; Intel and AMD),
  where Settings → Screen sharing asks for it; off unless switched on.
  The processor's encoder stays near 1080p at 60 pictures a second. libva
  is looked for when a share starts, not needed to start the program, and
  a share falls back to the processor when the card has no encoder or
  fails a picture. **Not tried on a graphics card**: it was written and
  tested on a machine without one, against libva's headers and a stand-in
  for libva. `README.md` says what to run on a machine that has one.

# 0.1.0

The first release of the native client: 0.1.0-rc.2, below, with what a
review of the whole repository found fixed (PipeWire 0.9, so it builds
against PipeWire 1.5 and later; an exported identity readable only by its
owner; notifications that show text and never markup; a ceiling of its own
for downloads; an imported name checked; a late failure of an old share
ending no newer one; its Start menu entry apart from the Electron app's).
The list under "Not tried" still holds.

## Since 0.1.0

- **Screen sharing on Windows** captures with Windows.Graphics.Capture
  where Windows has it (10 1903 and later): from the GPU, so that what
  the GPU draws (games, video, browsers) is no longer black or slow to
  read, and a window is shared alone, without what lies over it. Else
  with DXGI desktop duplication (Windows 8 and later, screens only), else
  with GDI as before. A capture lost to a display change, sleep, a GPU
  reset, a prompt or the lock screen is made again, or the next way is
  taken, and the share goes on; the best way is tried again later.
- **The screen's sound on Windows** leaves this program's own sound out
  (WASAPI's process loopback, Windows 10 2004 and later), so that the
  call's voices are not sent back to the call. On an older Windows it is
  still all that is played.
- None of this has run on Windows itself (see "Not tried").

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
  (`@everyone`, `@here` where allowed), reactions with an emoji picker
  and, when one is pointed at, who gave it (asked of the server for the
  messages on screen; only those who signed are named), editing (Up in an
  empty line), deleting, several lines (Shift+Enter). A message may be as
  long as the server says, and the line counts down its last 400
  characters. Where a line will vanish is said by its placeholder.
  Unread marks, days, local times, a draft per channel, and older messages
  as one scrolls. Jumping to a message, and back to the present. Every
  message says whether its author signed it.
- **Files.** Attached to a message (picked, dropped, or pasted: files, or
  a picture alone, from the clipboard), uploaded in pieces
  that resume. Pictures shown small, at the web client's sizes, and
  opened large in a viewer over the window as on the web: it zooms (its
  buttons, + − 0, the wheel, a double click), is dragged once larger than
  the window, steps to the message's other pictures (← →), saves the
  picture and opens it in the browser. Other files downloaded. Each file is checked against the hash its author signed.
  Where photos were taken is stripped before they go, if wanted. A file
  browser per channel sorts by name, size, date and uploader. In it files
  are uploaded into a folder, renamed, moved into a folder there is or a
  new one, deleted, and shown in the chat.
- **Ephemeral messages.** Text and files (8 MB in all) to whoever is
  connected now and may see the channel, in conversations too; pictures
  among them shown, and opened in the viewer; kept by
  nobody, here only in memory, and gone when the time the sender chose
  runs out, when dismissed, or when the program ends. Ctrl+E or the timer
  in the line to write in. Files arrive in pieces and are checked against
  the hashes their sender signed; they are written to disk only where they
  are saved. Notifications for them never carry their text.
- **People.** The members list with roles and who is online, guests
  folded at its foot where the server tells them from members, a card for
  each (from the list, from a message's author and from a mention), direct
  messages (and who may start one), blocking, a picture of
  one's own. A server is told that one does something (a key, a click),
  twice a minute at most, so that others see for how long one has been
  idle. A poke from the card asks someone for their attention, with
  a line of why; one that arrives knocks twice, stands at the top of the
  window until dismissed and, with the window in the background, is a
  notification (where the server has pokes; at most four shown per server,
  and one sound and notification every two seconds).
- **Cases and the collection.** As on the web: cases earned in voice or
  given by the owner, with news of them at the top of the window; the
  collection behind the button beside one's name and in one's own card,
  where a case is opened (the latch, the strip, what was in it, with its
  sound), the items are sorted and filtered, worn and discarded, and one's
  card is shown as the others see it. The picture behind every card is
  what its member wears, the picture they chose, or their key's. The owner
  switches cases on and off and gives them, from the server's settings or
  a member's card; the audit log says so.
- **Notifications.** On the desktop, per server and channel as on the web
  (all, mentions, nothing), with or without the text, and for reactions
  to one's messages if wanted. A click opens the channel. The window's
  title counts mentions. The bell in the channel's header lists what was
  said to one or done to what one wrote, on every server: mentions,
  direct messages, pokes and reactions. An entry opens its server, its
  channel and its message; they are read one by one, as their channel is
  read, or all at once, and cleared. The list is kept on this device.
- **Direct messages.** Their own view, from the top of the rail, with the
  conversations of every server, newest first, a new one with anyone on
  any server, and the ones put away in a list of their own (folded or
  not, as the direct messages). A conversation is archived and taken out
  again from its row, on every device of the person, and comes back by
  itself with the next message.
- **Moderation and administration.** Invites (made, listed, revoked),
  roles (making someone a member in good standing, or a guest again,
  among them), time-outs, kicks and bans with reasons, the audit log in
  the web client's words, read on past entries one is not shown.
  Channels made, renamed, reordered and deleted, with who may see and do
  what in each (groups and their access, deleting others' messages among
  it). The server's name, icon and who may
  invite.
- **Voice.** Joining and leaving, mute, deafen, who is in which channel
  and who speaks. A voice channel is written in too, where the server has
  it (`voice_text`): a click on its row opens its messages (a double click
  joins), a button beside it says what is unread there, and above its
  messages who is in it sits around a fire, and in front of the screens
  they watch, as on the web. A volume per person. The microphone and speakers of
  one's choice, also changed in a call that runs: the call goes on. A
  device that is unplugged in a call is made up for by the system's
  default one, said once, and gone back to when it is there again. Push
  to talk on a key of one's choice, while the window is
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
  the desktop's own dialog chooses, once: the desktop's token for that
  choice is kept (`screencast-token`), and the next share is asked with it,
  so that a desktop that remembers does not ask again ("Ask me which screen
  again" in the share menu lets it go). The dialog can be left by stopping
  the share. A desktop with no portal, one that refuses, one that
  does not answer (20 s; the person's choice has 5 minutes) and one that
  ends the stream (the desktop's own "stop sharing", the screen gone) say
  so in words and end the share. The screen's sound goes with it: on
  Linux and Windows without one's own (PipeWire; WASAPI's process
  loopback, on Windows 10 2004 and later, and all that is played before). On Linux the
  share menu lists the programs that play sound (32 at most): every one
  is heard, or those ticked, and a share that runs follows a new choice
  without being started again. One's own share
  is shown small in the voice panel, and with it what it sends right now
  (`1080p · 60 fps · 7.8 Mbit/s`). A share follows its connection: it is
  told what the way to the server carries and sends that much, "text and
  code" with fewer pictures, "games and video" smaller, down to the web
  client's floor. Up to six screens are watched at
  once, one large or beside each other in one or two rows. One of them, or
  all, fills the screen (its button, or a double click; Escape goes back). Each shows who watches. A screen's sound has a volume
  and can be muted. H.264 in both directions.
- **The desktop.** A tray icon (show, mute, deafen, leave, quit) that the
  window can be closed into. Keys that mute and deafen while another
  program is in front. On Windows, built but not run there (see "Not
  tried"): toasts that show the program's name and mark and open the
  channel when clicked, the same tray and close-to-tray, the same keys,
  and the taskbar button flashing for the five events one chooses; under
  Wayland the compositor is asked for attention instead. The desktop app
  has no start with the system, no `schatter:` link handler and no
  overlay on the taskbar button, and this program has none either.
- **Coming back.** A lost connection is made again by itself, and the
  voice channel is joined again. A shared screen goes on in the call that
  follows without being chosen again.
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

The web client does these, and this program does not:

- **Cases, the collection and skins**, and the picture behind a person's
  card: none of it is shown, opened or set here.
- **The inbox** (the bell) and notifications of reactions to one's
  messages.
- **Conversations of all servers in one view**, with its archive, and
  the "New message" dialog: here a conversation is opened from a
  person's card, on the server it is on.
- **Sound and film played in the chat**: a sound or a film attached to
  a message is a file to download.
- **The changelog** ("What's new").
- **Zoom** of the whole window, and the **taskbar's flash** for a
  mention.
- **Updating itself**: see below.
- **Bringing along** what a browser or the desktop app kept, other than
  the identity (which is exported there and imported here): servers,
  settings and one's own sounds are set up again.

Smaller things, where what is there differs:

- **Who reacted** is said in a chip's tooltip, and the number on the chip
  stays the server's count; the web client counts the signed reactions
  itself and shows that. Of a message with more than 1000 reactions, those
  past the first 1000 are not named.
- **A person's card opens from a message** by a press on its author's name
  or picture or on a mention, with the pointer. Of someone who is no
  longer a member it does not open.
- A picture pasted from the clipboard is written to `pasted/` in the
  program's folder to be sent from, and cleared away a day later.
- **Access lists**: where a channel has no list of its own, the dialog
  says who may by default, not what the server's own default list says.
- An entry of the audit log nobody signed says "not signed: only the
  server says so", where the web says "not signed".

And where they differ otherwise:

- An animated GIF stands still, in the chat and in the viewer, at its
  first picture. The viewer shows a picture at most 4096 pixels a side
  (one larger is made that small, and its size is still said as it is).
- One's own ephemeral pictures are shown as files: they are not kept in
  memory here, the web client shows them from what it read.
- The viewer is zoomed with two fingers only where a trackpad sends a
  pinch as the wheel with Ctrl; the web client also takes a touchscreen.
- The bell's list and the list of direct messages show no member's card
  when a row is pointed at, as the web client's do; a click opens the
  entry or the conversation. Conversations put away in a browser before
  the server kept the archive are not taken over (the web client moves
  what that browser kept).
- A channel is held 2000 messages at a time: scrolling back past that
  lets the newest go and pages them in again on the way down, where the
  web client keeps all it loaded. Both reach the first message.
- Cases: the pictures stand still. No gloss follows the pointer, foil
  does not drift and the stars of gold items do not twinkle; the mark of
  the strip does not jump at each tile, and the crate does not squash
  unevenly. The tiles that fly past before the strip slows show only
  their tier's colour. The number of cases to give is set with − and +.
  One's own card picture is not chosen here (the web client's profile
  does it).
- Neither updates itself. As the desktop app does, it says when a server
  it is on hands out a newer release of it (servers list the native
  client's packages beside the desktop app's), and the link opens in the
  browser. (Since 0.1.0 it updates itself: see above.)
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
  - with nothing picked that tone is not in it; the player is listed by
    its name, is heard once it is picked in the share that runs, and
    is silent again once let go;
  - the whole program shares its screen with that sound, and the other
    participant hears it as a clean tone;
  - in a "room" whose speakers play into the microphone, through ALSA as a
    sound card is, echo cancellation brings the echo from -22 to -48 dBFS
    and keeps a voice in the room at -9 dBFS.
- `wayland.sh`:
  - the program asks the real `xdg-desktop-portal` for a screen and reads
    the PipeWire stream it is handed, every pixel as sent. A stand-in takes
    the compositor's place, for what a compositor never does: the person
    cancels, the desktop fails, never answers, or ends its stream; the
    share is stopped while the dialog is open; there is no portal at all;
    a token is handed back and a bad one is not passed on.
  - its window is drawn as a native Wayland client (no X) into a headless
    Sway, read back with grim.
- `wayland-share.sh`, on **Sway 1.9 (wlroots, headless, software
  rendering) with the real `xdg-desktop-portal` 1.18, `xdg-desktop-portal-wlr`
  0.7.1, PipeWire 1.0.5 and WirePlumber**, no GPU:
  - the whole screen is shared through the portal at its size (1280x800),
    in the colours the compositor draws, and follows what changes on it;
  - the portal's token comes with the choice, and the second share is
    asked with it and the backend is handed the choice ("restore data
    available");
  - the pointer is asked for as embedded and left out as hidden;
  - the screen's size changes from 1280x800 to 1024x768 while it is
    shared, and the pictures follow;
  - the compositor takes the screen away (`output disable`) and the share
    ends, in words, within seconds, and does not hang;
  - without a session bus the share fails in words;
  - the program's own share (`net.rs`, a real server, a call): sent at the
    screen's size, 1024x768 after the change, a second look at the screen
    with the token for the pointer being left out, stop and start again, and
    the screen going away ends the share with "The screen cannot be shared:
    the desktop ended the share".
  It needs one change to the portal backend: Debian's and Ubuntu's
  `xdg-desktop-portal-wlr` 0.7.1 refuses a compositor that has screen copies
  in memory only (no DMA-BUF format, which Sway has none of without a
  graphics card), so `./wayland-share.sh build-xdpw` builds the same
  program from the distribution's source with that one condition removed.
  The stock one was seen to refuse Sway here ("unable to receive a valid
  format from wlr_screencopy"); with a graphics card it does not, and was
  not tried. Where the script finds only the stock backend and it refuses,
  it says so and skips.
- `windows.sh`: the Windows build under Wine.
  - Every crate's tests and the program's own pass.
  - GDI captures a painted window as the whole screen and as that window.
  - The sound devices through WASAPI, in the PipeWire room, have the echo
    taken out.

## Not tried

- **Sharing a window under Wayland**, and the backends of GNOME and KDE
  (their own dialogs, which are asked by a person, and their sources:
  monitors and windows, windows that change size, and a stream that
  starts only when its window is shown). `xdg-desktop-portal-wlr` offers
  monitors only (`AvailableSourceTypes` is 1), so no window was shared
  anywhere; the code asks for both and takes what is offered. GNOME's shell
  headless with `xdg-desktop-portal-gnome` was considered (437 packages, and
  a dialog only a click answers) and not tried. The same goes for a DMA-BUF
  (the buffers asked for are memory that is shared, plain or by file
  descriptor, so a desktop is meant to give those), the pointer drawn
  into the picture (Sway headless has no pointer image; only that the
  portal was asked for it was seen), and a restore token a real desktop
  has expired (the portal asks again, as for no token).

- **On a real desktop, by a person:** a GPU (everything was drawn by
  Vulkan on the CPU), a compositor's own screen-cast backend (it needs a
  GPU), input methods, and keyboards other than the one `xdotool` types.
- **Windows itself.** The window as Rune draws it was not built for
  Windows nor started under Wine since the rewrite (the GPUI window was
  not drawn there). None of the capture made since 0.1.0 has run on a
  real Windows: Windows.Graphics.Capture, DXGI desktop duplication, the
  pointer drawn from DXGI's shapes, several monitors in one picture, a
  capture made again after a display change, sleep or the lock screen,
  and the fall from one way to the next were checked by the compiler and
  by tests of their arithmetic on Linux only. Wine has neither way, so
  under it every share should fall to GDI; `windows.sh` was not run
  since. The yellow border is asked away and
  has no setting yet. The
  screen's sound (WASAPI's process loopback, and the loopback of the
  whole output it falls back to) is refused by Wine; `tests/loopback.rs`
  and the ignored test in `src/process_loopback.rs` are for a real
  Windows with a sound device, which the CI runner does not have.
  `tests/windows_capture.rs` reads the desktop each way and is run by the
  Windows CI job. The Windows CI job is written to do the rest on a
  real Windows: start the program and read its window back, then install
  with the installer, start the installed program and uninstall.
- **Windows' desktop** (toasts, tray, taskbar flash, keys). Written from
  the systems' documents and Rune's code, built for Windows
  (`cargo clippy --locked --target x86_64-pc-windows-gnu --workspace
  --all-targets` is clean), unit-tested on Linux where the logic does not
  need Windows (what a toast says and that markup stays text, the menu,
  the tray's picture and words, when the taskbar is asked for) and tried
  on the Windows CI job where a runner can see it (Windows' own XML
  parser on hostile text, the identity in the registry, a toast handed to
  the notification service, the tray taking its icon, one instance per
  directory), which has not been started. **To try on a real Windows
  (10 or 11), by a person:**
  1. Start the installed program: Settings → System → Notifications lists
     "Schatter" with the mark. Have someone write in a channel while the
     window is behind another one: a toast appears with "Schatter" and the
     mark above it, the title and the line; its sound is the system's.
  2. Click it: the window comes in front (also when it was minimised, and
     when it was closed to the tray) on the channel of the message. Click
     one when the program was quit meanwhile: nothing opens (as with the
     desktop app).
  3. A message with `<b>x</b> & </text><image src=x/>` in it shows as
     those characters, in the title (a member's name can be made so) and in
     the line, with no picture; a message of thousands of characters shows
     a bounded one.
  4. Turn Focus Assist on: no toast pops up, and they wait in the action
     center; turn it off.
  5. Tray: an icon with the mark's four discs (grey out of a call, green in
     one, red muted or deafened, a green dot with a mention waiting)
     appears at once, also under "hidden icons"; the tooltip says
     "Schatter: in voice" and so on in the language chosen; a click shows
     the window and a second click puts it away; the right click opens
     Show, Mute, Deafen, Leave voice, a line, Quit (Mute, Deafen and Leave
     are grey out of a call), and each does what it says.
  6. Settings → keep in the tray: closing the window leaves the icon and
     the program, with a toast saying so the first time; Quit in the tray
     ends it. With the setting off, closing ends it.
  7. Restart Explorer (`taskkill /f /im explorer.exe`, then start it): the
     tray icon comes back (Rune re-adds it on `TaskbarCreated`).
  8. Settings → Messages → blink: in another program's window, have a
     direct message, a poke and someone joining the call arrive: the
     taskbar button flashes and stays orange until the window is in front;
     with the matching switch off, it does not; with the window in front,
     it does not; with Focus Assist on, it does not (Rune holds it back;
     Electron would flash).
  9. Settings → Voice: a key for mute and one for deafen (Ctrl+Alt+M and so
     on): they work while a game or another program is in front, and
     Settings says which key Windows refused (one another program holds).
     If they do nothing at all, `global-hotkey` is not getting the
     window's messages: say so.
  10. Start the program a second time (the Start menu, or the exe): the
      first window comes in front, also when it is in the tray, and the
      second ends. A start on another `SCHATTER_NATIVE_DIR` runs beside.
  11. Two monitors and a scale of 150%: the tray's picture is sharp, the
      toast's mark too. A second user account has its own identity (it is
      in `HKCU`).
  12. Uninstall: the program's entry under Settings → Notifications is
      gone, and `HKCU\Software\Classes\AppUserModelId\de.schatter.native`.
  Under Wayland (Sway, KDE and GNOME, a window behind another): a direct
  message makes the compositor mark the window (GNOME says the window is
  ready; Sway colours its entry; KDE blinks it); put away in the tray, it
  does not come back by itself.
- **A plug pulled.** That a call goes on with the system's default device
  when its microphone or headphones are lost, and goes back to the chosen
  ones when they return, was tried with two of ALSA's `null` devices and
  with a stream's error made up (`crates/audio`, one test of them
  `--ignored`), not with a real headset: what a real driver says when its
  device is gone, and how long the system takes to list it again, was not
  seen.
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
