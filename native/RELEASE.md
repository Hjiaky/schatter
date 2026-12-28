# 0.1.1

Everything the server of 2026-12-28 brought, which the patch notes
([CHANGELOG.md](../CHANGELOG.md), "Unreleased") tell of where they name the
Rust client: cameras, encrypted direct messages, screens in more than one
size, a sealed identity, bots, fusing, files for a time only. And a share
for games that the processor fell short of once gets its size back.

From this version on the program updates itself, to packages the release
key signed.

What follows was written for 0.1.0.

# 0.1.0

The first release of the native client: Schatter as a program of its own,
without a browser inside. It looks and works like the web client, in the
same themes, layout and words, in English and German, and does what the
web client does but for what is listed under "What it does not do yet". It
runs on Linux (X11 and Wayland) and is built for Windows.

It is here to be tried on real desktops. Scripts tried it, on machines
without a graphics card, a sound card or a person. **Nobody has used it on
a Windows desktop yet**: the Windows build was used by a script under
Wine, and its tests run on GitHub's Windows runner. "Not tried" lists what
that leaves open; [TRY.md](TRY.md) is the order in which to look at it.

## What it does

- **The web client's design.** Its nine themes, in the colours of its
  style sheet (a test reads `themes.css` and holds every one to it), three
  of this program's own, and an accent of one's own: eight quick picks,
  any hue and a strength up to 0.3, worn as the web client wears it (the
  theme keeps how light it is unless a strong colour cannot be shown
  there; then it moves as far as writing stays readable). Its spacing,
  type and icons. The server rail, the column of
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
  again only when asked to. A server that cannot be reached is tried after
  1, 2, 4 … 30 seconds and given up on after eight tries, and again when
  the network comes back; one that kicked or banned someone is not tried
  again by itself. Why a server is not there is said in the middle, in the
  web client's words.
- **An identity**, or several. The first start asks for a name or takes
  the file of an identity one has. One identity goes to every server, or
  another is chosen for a server when it is added. A file that holds an
  identity is never sent: attached or dropped, it is held back and offered
  to be kept instead. `.schatter-identity` files open with the program. A
  file that cannot be read is put aside, never written over, and a dialog
  says so.
- **Moving over from the desktop app.** The first start takes over what
  the Electron app left on this machine: the identity, the servers with
  their keys, the settings that mean the same here, one's picture, the
  conversations put away, and one's own sounds of the soundboard. The
  app's folder is read and never written, so it goes on working. What
  does not read is said, with the way by hand (export there, import here).
- **Bots.** Whom an admin marked as a bot is drawn as a robot, with "bot"
  beside the name. The commands it offers under a message are buttons that
  send exactly what is on them, and typing `/` lists them above the line.
- **Text.** Formatting as on the web (bold, italics, code, code blocks,
  quotes, spoilers, links), held to it by one list of 829 texts that both
  clients read (`client/scripts/markup.vectors.json`, written from the web
  parser; the web check fails where the file is stale, and the native
  tests where the two read a text differently). Replies, mentions with a
  list to pick from (`@everyone`, `@here` where allowed), reactions with an
  emoji picker (its search, the ones used last and the quick ones, and
  every group, as on the web, each with its name as its tooltip and its
  accessible name) and, when one is pointed at, who gave it (asked of the
  server for the messages on screen; only those who signed are named),
  editing (Up in an empty line), deleting, several lines (Shift+Enter). A
  message may be as long as the server says, and the line counts down its
  last 400 characters. Where a line will vanish is said by its placeholder.
  Unread marks, days, local times, a draft per channel, and older messages
  as one scrolls. Jumping to a message, and back to the present. Every
  message says whether its author signed it. A right click has a menu for a
  message, a link, a picture and a channel. A selection runs from one
  message into another and is copied as the web client copies it. Two
  people of one name are told apart by the start of their keys.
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
  new one, deleted, and shown in the chat. For admins and the owner it
  starts with **all channels**: one list of every file, the newest first,
  with its channel, and a field that filters by name.
- **Films and sounds in the messages** play where they are, with a
  browser's controls: play and pause, the time, a bar to seek on, the
  volume, speeds from 0.25 to 2 with the pitch kept, and a film large and
  full screen. A film plays in H.264, VP8, VP9 or AV1, in MP4 (in
  fragments or not), QuickTime, Matroska or WebM, with sound in AAC, MP3,
  Opus, Vorbis, FLAC or PCM; a sound in Ogg, FLAC, WAV, MP3, ADTS and the
  same containers. Up to 64 MiB, as on the web, and three at once. An
  animated GIF moves in the viewer and as a picture of an ephemeral
  message.
- **Ephemeral messages.** Text and files (8 MB in all) to whoever is
  connected now and may see the channel, in conversations too; pictures
  among them shown, and opened in the viewer, sounds and films played as
  in any message for as long as theirs is there; kept by
  nobody, here only in memory, and gone when the time the sender chose
  runs out, when dismissed, or when the program ends. Ctrl+E or the timer
  in the line to write in. Files arrive in pieces and are checked against
  the hashes their sender signed; they are written to disk only where they
  are saved. Notifications for them never carry their text.
- **Guest mode**, where a server has it. A guest sees the channels opened
  to guests and what was said there since they joined, is told that they
  are one, and is not offered what the server would refuse. The lobby's
  chat is open when they arrive. The owner switches the mode in the
  server's settings and is asked whether to make everyone there a member
  and whether to make a lobby. A moderator makes a guest a member from
  their card.
- **People.** The members list with roles and who is online, guests
  folded at its foot where the server tells them from members, a card for
  each (from the list, a message's author, a mention, a voice channel, a
  screen and a poke) and a menu on a right click, direct
  messages (and who may start one), blocking, a picture of
  one's own. As on the web, a card also opens when the pointer rests on
  someone for 0.4 s in the members list, a voice channel, the list of
  direct messages, the bell's list or a poke, and goes 0.24 s after the
  pointer leaves both the person and the card (a press in it keeps it);
  an arrow points from the card at the person. Someone who is no longer
  a member has a card too, from an old message or a mention, that says
  so. **The picture behind one's own card** is chosen, changed and
  removed in Settings → Profile, cut to a wide band as the web client
  cuts it (2:1 to 4:1, within what the strictest server takes, at last a
  JPEG), made ready off the window's thread and decoded within the bounds
  of any picture a server sends; it is kept here and brought to a server
  that was away when it says who one is (`set_card`). The profile shows
  one's own picture kept here where no server in view has it, and a
  server's settings show its picture. A server is told that one does something (a key, a click),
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
- **Notifications.** On the desktop, per server and channel as on the
  web (all, mentions, nothing), with or without the text, and for
  reactions to one's messages if wanted (on Windows as toasts). A click opens the channel. The window's title counts
  mentions. While the window is in the background its taskbar entry asks
  to be looked at (see below) for what the settings list under "Blink the taskbar
  icon": someone joining one's voice channel, a direct message (not one
  that is set to notify about nothing), a poke, someone sharing a screen
  or leaving. The first three are on, as on the web, and it stops when the
  window is in front again. The bell in the channel's header lists what
  was said to one or done to what one wrote, on every server: mentions,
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
  it). Who sees a channel is one choice, when it is made and in its
  settings: everyone with guests, members and up, moderators and up, or
  only some, who are picked in the settings. The server's name, icon, who
  may invite, guest mode, cases, and tables for games.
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
  in front, as in the web client. The web client's eight tones, with its
  pitches, lengths and levels: someone joining, leaving or starting to
  share, a poke (twice), and one's own microphone and headphones going off
  (falling) and on (rising), each answering the key or button that did it.
  The tones overlap as they do on the web, and are heard also when
  deafened (the one that says so would not be otherwise); the sounds on
  and the volume of the tones are the settings' as on the web. A test of the microphone in the settings: its level,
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
  coloured, given a role that may play them, and taken away. As on the
  web: a sound plays with a line around its pad until it ends, the same
  pad again stops it and another replaces it (a sound that was still
  loading when another was pressed does not come in late); nothing plays,
  and the board says why, while one is not in the call or is silenced (muted
  by a moderator, or listening only), and a sound that plays when one is
  silenced ends. The volume is a slider from 0 to 100 %, and a sound that
  plays takes it at once. The soundboard's button is lit while one plays.
  One's own sounds
  are as many as the role keeps (the add button goes when they are all
  used, the ones past that are dimmed and say why). A file that is no sound
  and one that is too large are told apart, and a name for a server's sound
  is cleaned and held to what the server takes (empty, longest, hidden
  characters) before it is sent, in the web client's words.
- **Screen sharing.** The whole screen, a monitor or a window, with or
  without the pointer, at the resolution, rate and bit rate of the web
  client's settings ("text and code" or "games and video", asked when a
  share starts, as on the web); what is shown, the pointer and the sound
  are in the same menu, and on a right click on the Share button, also
  while a share runs. Under Wayland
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
  all, fills the screen (its button, or a double click; Escape goes back).
  Each shows who watches and, where its sharer said, what it is called
  ("Olivia is showing: Factorio"), as does the channel's list. A screen's
  sound has a volume and can be muted. A share is sent in H.264, and goes
  on in VP8 for everyone once someone watches who cannot show H.264. It is
  encoded by the processor, or by the graphics card where the settings ask
  for it (VA-API on Linux, Media Foundation on Windows; off at first, and
  tried on no card) once the card has shown made-up pictures as they went
  in; every frame of it is checked and decoded before it goes out, and one
  that fails is left for the processor until the program is started anew.
  A screen that does not change is sent once a second. Windows captures with Windows.Graphics.Capture, else
  DXGI desktop duplication, else GDI: with the first a window is shared
  alone, without what lies over it.
- **Settings.** The web client's pages, control for control: the name
  (what a server would refuse is said before it is sent), the picture,
  the identity; the microphone, its gate, the test, the tones, keys that
  work in other programs (a key that cannot be used is said to be so);
  screen sharing, with what a share sends right now; notifications, also
  for reactions to one's own messages, and what makes the window ask to
  be looked at while it is in the background (someone joining or leaving
  the call, a direct message, a poke, a share starting: its taskbar
  entry asks for it); the language, themes and accent, faces,
  less motion (faces stand still, nothing travels, liquid metal rests);
  the version, where the source is, and the patch notes. A server's
  settings, its audit log (every entry in a sentence, what is not
  understood said to be that), invites (a link is made when asked for,
  not by opening the dialog), groups and access lists (all eight, for
  voice channels too) as on the web.
- **The keyboard.** Tab reaches what the pointer does: channels,
  servers, members, reactions, emoji, sounds, themes. Return and Space
  press what has the keys; Return in a dialog's field does what its main
  button does. The arrow keys, Home and End move in menus, in a select's
  list and between the pages of the settings; a menu opened with the keys
  has them. Escape closes what is open, innermost first: an explanation,
  a menu, a dialog, the soundboard. A question (delete, leave) has its
  answer under the keys when it is asked, and the keys go back to what
  opened a dialog or a menu when it closes. Inside messages too (the
  author, a reply's quote, Show more, a code block's Copy, Send again),
  and the rail, the direct messages, the bell's entries and the seats
  of a voice channel. The ring around what has the keys is the web
  client's, two pixels of the accent. A text field's right click (or
  the Menu key) gives Cut, Copy, Paste and Select all: the desktop's own
  menu on Windows and macOS, one drawn in the window on Linux.
- **The desktop.** A tray icon (show, mute, deafen, leave, quit) that the
  window can be closed into. Keys that mute and deafen while another
  program is in front. One program runs for one folder: a second start
  shows the window of the first. On Windows, seen by no person yet (see
  "Not tried"): toasts that show the program's name and mark and open the
  channel when clicked, the same tray and close-to-tray, the same keys,
  and the taskbar button flashing for the five events one chooses; under
  Wayland the compositor is asked for attention instead. The desktop app
  has no start with the system, no `schatter:` link handler and no
  overlay on the taskbar button, and this program has none either.
- **It updates itself**, on the person's word: when a server one is on
  offers a newer release that is signed with Schatter's release key, a
  notice names it and the server. Update loads and checks it, Restart puts
  it in place. An AppImage in a folder it may write to and a copy the
  Windows installer put in place can do that; anything else gets the link
  to the download. An offer the release key did not sign is not shown.
  After an update the program offers the patch notes, which are also under
  Settings → About.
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
  Ctrl+Shift+G). Sitting at a table before the others have come, the
  Games button is in the accent and its menu says "At your table: 1 of 2
  are here" with a way to leave; the invitation says one is at the table. Only shots travel; both programs
  compute the same table and compare its hash after every shot. The game
  is a WebAssembly module run in a box that cannot reach files, the
  network or the identity; the program signs what it sends. Where tables
  are off it says so, and a game under way ends with the reason. The
  balls klack, the cushions thud, a ball dropping in rattles: sounds made
  on this machine and heard only here (Ctrl+Shift+K or the button switches
  them off; deafened, they are silent too).
- **With the web client.** Both in one voice channel hear each other and
  watch each other's screens (`interop.sh`, against Chromium, 25 checks).
- **Packages.** What the desktop app is released as, an AppImage and a
  Windows installer for the current user, and beside them a tarball, a
  deb and an rpm for Linux and the Windows program alone (`native.yml`,
  README → "Packages"). Each Linux package brings the desktop entry, the
  icon in eight sizes and the metainfo; the deb and the rpm name the
  libraries. Every package of the program (the four for Linux and the
  installer; the Windows program alone is one file and carries none) holds
  `THIRD-PARTY-NOTICES.txt` beside the licence: the licences, patent
  licences and notices the libraries in the program carry, made from
  `Cargo.lock` by `packaging/notices.sh`, which Settings → About names
  (README → "Packages"; the gaps that remain are in `docs/ARCHITECTURE.md`
  → Known gaps 34). The Windows program and installer carry icon and version;
  the installer makes an entry in the Start menu and on the desktop,
  uninstalls, and can be run without a window over a running program
  (`/S /RUN`, or `/S --updated` as the program updating itself runs it). With them come `SHA256SUMS` and
  `schatter-native-<version>.json`.

## Why these libraries

What the program decodes and encodes itself, and why with these crates.
What holds each of them is in `docs/ARCHITECTURE.md` → "The native client".

**VP8** is `vp8-encoder` and `vp8-decoder` 0.1.3 (Alakazam Labs; `(MIT OR
Apache-2.0) AND BSD-3-Clause`, the BSD part from the reference decoder of
RFC 6386), in Rust, with nothing built from C and nothing needed on the
system. No crate builds libvpx from bundled source as `openh264-sys2`
builds OpenH264: `env-libvpx-sys`, `libvpx-native-sys`, `vpx-sys` and
`media-codec-vpx-sys` link the system's, `shiguredo_libvpx` fetches it at
build time, `hwcodec-libvpx-src` carries its source and builds nothing.
The encoder's pictures decode to the same bytes in libavcodec and libvpx,
and Chromium's VP8 decodes here to libvpx's. On one thread (an Intel Xeon
at 2.3 GHz; `cargo test --release -p schatter-video --test speed --
--ignored --nocapture h264_and_vp8`, a desktop with scrolling text and
moving video, 300 pictures; OpenH264 has since been given up to four
threads, and takes about 7.5 ms for 1080p):

| | H.264 (OpenH264) | VP8 |
|---|---|---|
| 720p at 30, 3 Mbit/s: a picture | 4.1 ms (slowest 18) | 17.1 ms (slowest 37) |
| 1080p at 30, 6 Mbit/s: a picture | 9.8 ms (slowest 33) | 39.2 ms (slowest 81) |
| what came out at 720p / 1080p | 0.23 / 0.73 Mbit/s | 3.0 / 6.0 Mbit/s |
| decoded by a viewer (into the picture drawn), 720p / 1080p | 4.1 / 7.0 ms | 6.9 / 15 ms |

So VP8 does 720p at 30 with room and 1080p at about 25 a second; such a
share gives up size or pictures by the same rule as any other the
processor cannot keep up with.

**VP9 and AV1 in films** are `fabric_vp9` and `fabric_av1` 0.1.1 (MIT or
Apache-2.0, safe Rust without dependencies, after libvpx's and libaom's
decoders, whose licences and patent grants come with them). They matched
libvpx and dav1d to the byte on the streams tried here. Both work on one
thread without SIMD: a picture of 720p takes VP9 some 27 ms and AV1 some
45, one of 1080p 60 and 105. So a VP9 film of 1080p at 30 a second falls
behind its sound, an AV1 film already at 720p, and each time it is a
second late it goes on from the last keyframe due.

## What it does not do yet

`INVENTORY.md` goes through the Electron client, every component of
`client/src` and every function of `desktop/*.js`, and says for each
thing whether this program does it, with the place in both: 1146 lines,
1114 of them present, 1 partial (the sound of a share on Windows), 1 that
differs on purpose (six screens watched at once), none absent, and 30
that only a browser needs. It was counted before guest mode, the list of
all channels' files and the titles of shares, which are not among its
lines. What is missing, what a person would miss most first:

1. **Films in HEVC, and AV1 at speed.** A film plays in its message
   when its pictures are H.264, VP8, VP9 or AV1; HEVC, which a browser
   plays only where the graphics card decodes it (Chromium does not
   decode it in software), is a file to download here, and says so, as
   is AV1 of the professional profile (12 bits, 4:2:2), which
   `fabric_av1` does not decode and phones and recorders do not write.
   Decoders of HEVC in Rust do exist now: `rust_h265` 0.4.1 (MIT or
   Apache-2.0, no dependencies, 41 `unsafe` places, threads of its own)
   and `rusty_h265` 1.0.0 (Apache-2.0, `unsafe` forbidden in itself but
   its sample loops in a crate of SIMD kernels, `rusty_h265-accel`, that
   allows it). Neither was taken: the browser client does not decode
   HEVC in software either, both are a few weeks old, and HEVC's patents
   are licensed through pools (Access Advance, Via LA) for a fee, where
   AV1 comes with a royalty-free patent licence from the members of the
   Alliance for Open Media. The graphics card's decoder (VA-API, Media
   Foundation) would be a new path for hostile streams into drivers. AV1
   is decoded on one thread without SIMD, more slowly than a browser
   does it: a film of 720p at 30 a second and above falls behind its
   sound and goes on from keyframe to keyframe. Sound in AC-3, E-AC-3 or
   ALAC is left out of a film, which plays without it (no decoder in the
   lock either). Three files play at once, where the browser plays any
   number.
2. **Windows, used by a person.** Everything for Windows is built, and
   what a script or a test could reach has run under Wine or on GitHub's
   runner ("How it was tried"). The rest is under "Not tried".
3. **A title for one's own share.** The program shows what others call
   theirs. It neither offers the title of the window one picked, as the
   desktop app does, nor takes one that is typed.

A channel is held 2000 messages at a time, and the logs of 24 channels,
as in the web client: scrolling back past that lets the newest go and
pages them in again on the way down, in both.

## Where it differs

Each line says whether it is so on purpose, or what it would take to do
as the web client does. Films and sounds in messages, the picture cache
and what is Windows' or a graphics card's alone are left to their own
pages.

On purpose:

- **Six screens are watched at once**, where the web client has no end
  of its own. Each is a decoder thread that decodes every frame: six of
  1280 × 720 at 30 take 120 % of a core (see "What it costs"), and a call
  holds up to 50 others who may all share. `docs/ARCHITECTURE.md` → The
  native client names six as the most a server can make this program
  decode; a browser decodes on the graphics card.
- **Who reacted**: of a message with more than 1000 reactions, those
  past the first 1000 are neither named nor counted once they were
  checked. The core checks at most 1000 signatures of one frame; the
  server lists up to 2000.
- A picture pasted from the clipboard is written to `pasted/` in the
  program's folder to be sent from, and cleared away a day later: an
  upload is sent from a file.
- An entry of the audit log nobody signed says "not signed", as on the
  web, and is marked as one that is not to be trusted.
- The one-line preview of a message (notifications) says an address with
  a host of other than ASCII as it is shown, in Punycode, where the web
  client's says it as typed: a notification is no place for a look-alike
  host.
- A mention's name is drawn isolated from the text around it, which the
  web client does not do. A name that a server made up and that holds a
  direction override cannot turn the words after it around.
- A link's host is read by the `url` crate (the WHATWG parse a browser's
  `new URL` follows); the two can still disagree on a host that a newer
  or older Unicode table maps differently.
- The patch notes count by the desktop app's versions: they are its
  notes, and this program counts its own.
- Keys: the web client has no shortcuts of its own; the ones here
  (README) are this program's.
- The taskbar entry asks to be looked at by the window's mark on X11, by
  asking the compositor under Wayland (what it shows is the compositor's
  to say) and by `FlashWindowEx` on Windows (seen by nobody yet), as the
  desktop app flashes its own; neither blinks its title, which only the
  browser's tab does.
- Packages: none for macOS (the desktop app has none either, and the
  program was never built there); x86_64 only. The release key signs the
  two packages that update themselves (the AppImage and the installer) and
  no other; Windows itself knows no signature of the installer unless
  a Windows certificate is given to the workflow; no `schatter:` link
  and no start with the desktop (the desktop app has neither). The
  Linux packages are built on Ubuntu 24.04 and need its glibc (2.39) or
  a later one, where the desktop app's AppImage runs on older systems.
  The deb names its libraries as Debian 13 and Ubuntu 24.04 do.

Not done yet, and what it would take:

- **The viewer** is zoomed with two fingers only where a trackpad sends a
  pinch as the wheel with Ctrl; the web client also takes a touchscreen.
  It would take Rune's touch events in `ui/viewer.rs`, two points
  followed from their first distance; and a touchscreen to try it on.

Neither client has, and so not a difference: strike-through, headings,
lists, emoji codes (`:name:`), channel or role mentions, big emoji-only
messages, skin tones or custom emoji in a message (the server and the
core have no custom emoji either: a change of the protocol and of
`client/src/lib/markup.ts` first). Games: pool and Schrottdrift, at the
same tables as the web client's, which does not do either what is not
done here: a lost connection or a gap in a sender's numbers ends the game
(nothing catches up from a log), someone who comes after the players
watches only from what arrives after them, no result is posted, and pool
has no clock per turn (Schrottdrift's is the players' own). Why a game
ended is said in the window's language, in the web client's words.

Left to their own pages (films and sounds in messages, the picture
cache):

- **A film's controls** have no picture-in-picture and no download (the
  tile's download is beside it, and the large view has one); their menu
  holds the speeds alone. Hidden, they still take a press where they
  were, where a browser's take it for the film. At most three files play
  at once (`docs/ARCHITECTURE.md` → The native client: each holds its
  file, its table and its decoder, up to some 590 MB at worst), where a
  browser plays any number; a fourth takes the place of the one that
  started longest ago. A film smaller than the screen is drawn larger in
  the large view, as the browser's full screen does. A film's picture is made no larger than 1920 a side to be
  kept and drawn, and a time is written to the second as the browser
  writes it.
- An animated GIF moves in the viewer and as a picture of an ephemeral
  message, as in the web client; in the chat a picture's thumbnail stands
  still there too, since the thumbnail is a still. At most 200 frames and
  96 MB of them are kept, from a canvas of at most 2048 pixels a side
  and each frame at most 1024 a side; a GIF with more is cut where it
  stops fitting, and goes round from there; a larger canvas stands still.
  A GIF's own count of loops is not kept: it goes round for ever. At most
  nine move at once, and none while the window is behind others or the
  system asks for less motion. The viewer shows a picture at most 4096
  pixels a side (one larger is made that small, and its size is still said
  as it is).

## Known to be wrong

- **The window is drawn with Rune, which is not released.** It is taken
  at one commit (`Cargo.toml`), two of its crates from a copy with three
  changes to its CPU painter and X11 frames and a fix for Wayland
  (`../third_party/rune`, `RUNE-CHANGES.md`), and Rune takes no pull
  requests: what is wrong in it is reported there or worked around here.
  Everything was tried with Vulkan on the processor, nothing on a graphics
  card (see "Not tried" and the lines below).
- **A scale changed while the program runs, on X11** (the desktop's
  `Xft/DPI` through its settings daemon) is not followed as it should
  be: Rune's winit makes the window twice as large and keeps drawing at
  the old scale until the window is moved; then it draws at the new one,
  but a click misses what is drawn. Started again, it is right. On X11 one
  scale holds for all monitors; Wayland and Windows give each its own.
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
  window: formatting, replies, reactions, the settings (their pages with
  the arrow keys, a switch with Space, an accent picked with Return and
  moved with the arrows, all kept in `settings.json`), a second server, an
  update offered, the file browser and the soundboard, the bell and the
  direct messages, pictures and the viewer, a voice channel's chat; a
  second test opens cases, and a third is a guest in the lobby who is made
  a member, then the owner who switches the mode. The tray is
  registered with a stand-in StatusNotifierWatcher on D-Bus, its menu read
  and clicked. A notification is clicked through a stand-in daemon.
- `interop.sh`: the same with the web client in Chromium (25 checks).
- A long call on a bad network (`SCHATTER_E2E_ROUGH_MINUTES`). The other
  side loses one frame in ten and sends the rest up to 100 ms late, in
  bursts. Over ten minutes the program played her at every one of 541
  reports of her level, and sent its own voice every second.
- `screens.sh`: Xorg on its dummy driver, with real RandR.
  - Cut into two monitors, sharing offers both and captures each at its
    size and place.
  - The scale set as a desktop sets it (`Xft.dpi` with `xrdb`; Rune's
    winit reads `WINIT_X11_SCALE_FACTOR`, then XSETTINGS, then `Xft.dpi`,
    then RandR's sizes). At 1.5 and 2 the program's button covers 2.26 and
    4.02 times the pixels and is 1.50 and 2.00 times as tall; its label is
    drawn at that density, not enlarged (the half-covered pixels at the
    letters' edges are 67 and 65 % of their share at 1); a click just
    beside the button does nothing and one just inside its far corner
    presses it, at 1, 1.5 and 2; the zoom (Ctrl+= twice, 1.2) multiplies
    with the scale (1.44 times the pixels); the window is captured at its
    device size (2800 × 1720 at 2), the button in it as on the screen.
  - Not tried there: a window moved between monitors of other scales
    (the dummy driver has one output) and a scale changed while it runs
    (see "Known to be wrong").
- By hand, the window in a headless Sway (`wayland.sh`'s) at `output …
  scale 2` and `1.5`: 4.02 and 2.22 times the pixels, 2.00 and 1.48 times
  as tall, the letters' edges 64 and 69 % of their share at 1 (drawn at
  the fractional scale, not enlarged by the compositor).
- `verify_memory.sh`: 320 and 480 thumbnails of 960 pixels in a channel,
  the program's fetches counted and its memory read, 20 quiet seconds and
  30 with a message a second. 320: each fetched once (in 4 seconds), none
  again, its own memory (`RssAnon`) 8 → 211 MB, all of it 98 → 375 MB (a
  debug build and lavapipe's LLVM add 150 MB of their code as the window
  draws). 480: the 400 newest once, none again, 8 → 237 MB; with the
  server's limits per address the same, 8 → 127 MB.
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
- `wayland-share.sh` on **Ubuntu 26.04's Sway 1.11, `xdg-desktop-portal`
  1.21.1, `xdg-desktop-portal-wlr` 0.8.1 (stock: it takes screen copies in
  memory, through `ext-image-copy-capture`), PipeWire 1.6.2 and
  WirePlumber**, in a chroot of that release (the programs built on Ubuntu
  24.04, against PipeWire 1.0.5's headers), no GPU. PipeWire 1.6 maps this
  backend's buffers with no access, as they are marked neither readable
  nor writable, and a program that maps them dies of the first picture.
  This one did, and reads the buffer's file now (`pread`):
  - the whole screen at 1280x800, its colours, the token and the second
    share asked with it, the pointer asked for and left out, the screen
    taken away (the share ends in words), no session bus, and the
    program's own share in a call (but for the change of size, below): as
    on Sway 1.9;
  - a change of the screen's size: this `xdg-desktop-portal-wlr` mostly
    dies over it (in nine of ten tries here; it asks Sway for a second
    frame while one is outstanding, "session already has a frame object",
    a protocol error, and Sway drops it), and the share then ends in words
    ("the desktop ended the share"), the program going on; the one time it
    lived, the pictures followed to 1024x768. The script says which
    (`KNOWN` or `PASS`), starts a dead backend again, and leaves the change
    of size out of the program's own share under a backend that copies the
    screen this way (`SCHATTER_WAYLAND_RESIZE=0`).
- `packaging/try-linux.sh`: the tarball, the deb, the rpm and the AppImage,
  made from a release build here. Each was unpacked into a root of its
  own; its entry and metainfo validated; its program started on a virtual
  display until the window was there (the form that asks for a name, with
  the icon in the title bar). The AppImage and the tarball wrote their
  entry under the home they were given, the others none. The deb was also
  installed into an empty root with `dpkg --root`, listed and removed, and
  `apt-get install -s` found every library it names. The rpm was only
  read (`rpm -qpR`) and unpacked, on Ubuntu: no system with rpm installed
  it.
- The installer, under Wine 9 with a stand-in for the program (made by
  NSIS 3.09; the workflow uses 3.11): `/S` put the program, the
  uninstaller, both entries and the registry's lines in place; run again
  with `/S /RUN` while the stand-in ran, it waited for it to end, wrote
  over it and started it; with one that did not end it gave up after 30
  seconds with 2 and left the old program as it was; the uninstaller took
  everything away.
- `windows.sh`: the Windows build under Wine.
  - Every crate's tests and the program's own pass, the games' among
    them; the window is drawn; the installer installs and uninstalls.
  - GDI captures a painted window as the whole screen and as that window.
  - The sound devices through WASAPI, in the PipeWire room, have the echo
    taken out.
  - The program's window read back with GDI (`tests/windows_window.rs`),
    and its identity in the registry with its picture
    (`tests/windows_shell.rs`).
- `windows-use.sh`: the Windows build in use under Wine 9, with the real
  server, a participant made of the core and the Linux build on a second
  display, in about a minute, and an update in four (most of it NSIS
  packing):
  - a name typed into the welcome screen, the server joined with an
    invite, messages both ways, signed;
  - a file attached through Wine's Open dialog, arriving whole; one
    saved through its Save dialog, which starts in Downloads;
  - the settings, and the microphone tested there: a tone of 440 Hz
    played into the room reads −12 dB through WASAPI; the devices list
    PipeWire's;
  - a call of three: what the others say is played through WASAPI into
    the room, recorded there (the core's 600 Hz whole, 98 % of its 20 ms
    frames clean; the Linux build's 1000 Hz as clean as it arrives from
    it, which is not always), and a tone of 440 Hz in the room goes
    through WASAPI's microphone to both;
  - its screen captured with GDI (1600 × 1000, the window on it) and
    watched by the core and by the Linux build; the Linux build's screen
    watched in it;
  - pool for two at the window, both games at one hash after the break;
  - the window closed to the tray (a tray Wine can put its icon in:
    stalonetray), shown again by a click on the icon; its menu shows;
  - an update: 0.1.0 installed with the real installer, a server over
    HTTPS (a certificate from an authority in the Wine directory's
    root store) offers 9.9.9, Update loads and checks it, Restart hands
    it to the installer (`/S --updated`), which waits for the program to
    end, writes over it, starts it again, and the registry says 9.9.9;
    the new start removes what was loaded. (This ran before packages had
    to be signed.)
  It found faults of the Windows build, mended: two writes of one file at
  once were refused, the game host was not optimised, no file dialog
  opened (on Linux neither: Rune's dialogs are a feature that was not
  switched on), and a file saved was offered the temporary folder.
  Seen and not explained: under the script each start of the Windows
  program takes some ten seconds before its `main` (which reaches its
  window in a hundredth of a second, measured), where a start outside it
  takes half a second; once in seven runs a start of the installed
  program said nothing past its identity for a minute and the update
  test failed. Neither came back when tried alone.
- **On Windows itself**, by the workflow's Windows job on GitHub's runner
  (a server, 1024 × 768, no graphics card, no sound device, nobody there),
  which passed as a whole on 8 and 9 December 2026:
  - the tests of every crate and of the program; a toast handed to the
    notification service and taken, the tray's icon and menu taking every
    change, the program's identity in the registry; a second start that
    ends and shows the first window, and one on another folder beside it;
  - the screen read with Windows.Graphics.Capture, with DXGI and with
    GDI, and a window read alone with the first, whole and in its colours;
  - the window drawn and read back;
  - the installer: installed, started, run over the running program
    (`/S /RUN`), and uninstalled, with the entries, the version, the icon
    and the registry looked at.
  - Of the graphics card's encoder only that Windows lists none there.
    (What that job says of Microsoft's software encoder in a card's place
    is new and was not seen yet: see "Not tried".)
  Three faults that Wine had not shown were found there, and mended: a
  toast after the thread of the last one had ended crashed the program;
  Git changed the line ends of test files that are bytes; a second start
  that came while the first window was still being made went to a new
  process.
- **A share from end to end without a server** (`crates/share/tests/share.rs`,
  under Xvfb): painted colours arrive, a whole picture when asked, one
  picture a second of a still screen, new rates in the same stream, another
  size and VP8 in a new one, a target that is not there, an end in time.
- **A graphics card's encoder that misbehaves**, by stand-ins made of
  OpenH264 behind the place a card's encoder has
  (`crates/video/src/card_stand_in.rs`, `mft.rs`, and `tests/libva_stand_in.c`
  for VA-API): it fails when made, at its first picture, in the middle of a
  stream; says nothing for ever or for a while; does not come back from a
  call; panics; hands back bytes that are no H.264, frames cut off, a frame
  too large, a stream of another size or profile, whole pictures without
  parameter sets, never a whole picture when asked, and a correct stream of
  another picture. Each time someone watching is shown only pictures that
  went in, is at most 5 pictures without a new one, and the stand-in is not
  asked again. One that works, is two pictures late or leaves a few out is
  used.
- **The workflow** `.github/workflows/native.yml` runs the tests, `e2e.sh`,
  `share-sound.sh`, `wayland.sh`, `wayland-share.sh`, `screens.sh`, the
  packages and that Windows job, and has passed on both systems. It has not
  passed on the tree this release is made of, in which guest mode, the
  titles of shares and signed updates came together with the rest.

## What it costs

`measure.sh` (December 2026): the release build and, beside it, the web
client in Chromium 1243 with a window, as a stand-in for the desktop app,
against the same three servers on localhost: one with a hundred members
who are connected, a channel of 3000 messages (40 with pictures), a busy
channel and a call of four who take turns speaking; two smaller ones. Four
cores of a Xeon at 2.1 GHz, 15 GB, no graphics card (the numbers before
the screens were made cheaper, below, came from a Xeon at 2.3 GHz, where
the same build watched a screen at 127 % that here took 158 %). Memory is
PSS over all of a client's processes; the processor is in per cent of one
core.

Read them with three things in mind. Neither client had a graphics card:
Rune paints on the processor here (its `rune-cpu-paint` thread) and so
does Chromium, and that is most of what either costs while it draws. The
web client is on one server (a page is one server), the program on all
three. And Chromium is not the desktop app: Electron's own process comes
on top of these.

| | native | web client |
|---|---|---|
| start to a window with messages in it (the middle of five) | 51 ms | 671 ms |
| memory after start | 151 MB | 454 MB |
| processor, idle | 0.2 % | 1.5 % |
| frames drawn while idle | 0 a second | |
| a history of 3000 messages scrolled to its beginning | 9.5 s, 4.9 s of processor | 32.8 s, 41.7 s of processor |
| memory after it (2000 messages kept by either) | 158 MB | 705 MB |
| processor, a busy channel (two messages a second) | 4.9 % | 11.7 % |
| processor, in a call of five | 7.1 % | 41.5 % |
| memory in the call | 161 MB | 686 MB |
| processor, watching a screen (1280 × 720, 30 a second) | 100 % | 60 % |
| processor, sharing a screen | 67 % | 91 % |
| memory after the call | 175 MB | 708 MB |
| memory after four more calls, each with a share | 160 MB | |
| an hour's traffic in three minutes (3000 messages to the channel on screen, 1000 to others, replies, reactions, edits, deletions): processor | 34 %, 41 %, 44 % (its thirds) | 134 %, 136 %, 137 % |
| memory before it, and after each third | 160, 171, 176, 176 MB | 713, 895, 970, 1040 MB |

Watching more, the program alone (screens shared by members made of the
core, `measure.sh`; the call of five goes on beside them):

| | processor | frames drawn | pictures shown |
|---|---|---|---|
| 1280 × 720, 30 a second | 102 % | 30 a second | 30 a second |
| 1920 × 1080, 30 a second | 109 % | 32 | 30 |
| 1920 × 1080, 60 a second | 181 % | 55 | 53 |
| two screens of 1280 × 720 at 30 | 71 % | 46 | 60 |
| six screens of 1280 × 720 at 30 | 120 % | 54 | 179 |
| 1920 × 1080 at 30, filling the screen (1600 × 1000) | 184 % | 17 | 15 |

Memory while sharing (301 MB) is no longer in the first table: it is now
measured after the six screens and the screen that fills the window,
which leave their pictures to the allocator until the call ends (175 MB
after it).

The program holds 2000 messages of a channel and no more, so the second
and third third of the hour show whether anything else grows: 4.5 and
0.1 MB. `measure.sh` fails if the last third adds 15 MB, or two calls
after the first three do. The web client had not drawn all of the hour
when it ended (1680 messages in the page), and in earlier runs, where
its call came after the hour, it did not answer for four minutes.

Of the memory after start (159 MB when it was looked into), 45 are LLVM and 20 Mesa's drivers, which
Vulkan on the processor brings and a graphics card's driver does not, and
34 the program's own file.

### Cases that move

A case opened and left open, the collection's card wearing a gold item
(its foil and its stars move), the pointer away, the release build on
Xvfb at 1600 × 1000 with Vulkan on the processor (llvmpipe), 20 s
measured, `LOOK_APP=… cargo test --test look -- --ignored --nocapture
a_case_open_and_idle` (December 2026, the same machine):

| | before | after |
|---|---|---|
| a case open, idle | 0.2 % | 20 % (three runs: 20.2, 20.0, 20.5); 35 % where the prize was purple or gold as well (three pictures move) |
| the collection closed, idle | 0.2 % | 0.2 % |

Every tick is a frame of the window, and here each costs about 20 ms of
the processor however little moved (the stars alone 19 %, the foil alone
29 % at fifteen ticks a second; at ten, what is above): it is Rune
painting on the processor. With a graphics card a frame costs the
processor what Rune does to make it, a fraction of that. Before, the
pictures stood still and the window rested.

What the strip had of its pictures, by the trace (`case strip`): each
tile that reached the mark while it was drawn had its picture, 44 of 44
in three runs of the release build, 42 of 42 and 43 of 43 in a debug
build. Made at the strip's size only and the slow end first, the release
build had 11 of 44 (the ten at the end): a misty finish takes resvg
200 ms there.

### What the numbers showed, and what was done

Before and after are the build before these changes and the one above,
both measured by the same script.

- **Every message made every row.** A message that arrived made the rows
  of the whole channel anew, 2000 of them once it was full: 11.1 ms each
  time in the last third of the hour, 80 % of a core. Now the message
  makes its own row and the others stay, also when the oldest goes for
  it; every other change still makes all of them, with less for each (no
  copy of the log, a face looked up once for each author, a number for
  the text in place of the blocks written out): 2.2 ms each time on
  average, 38 %. A page of history makes them all: 6.5 ms on average
  before, 4.8 after.
- **A read mark for every message, and an error for most.** The program
  told the server how far the channel was read at every message. The
  server takes eight such requests a second, refused the rest, and each
  refusal came back as an error that made every row anew, twice, and was
  shown as a notice. With the change above alone, 56 % of the times the
  rows were made it was still all of them. The mark is now told once a
  second at most, and an error makes rows only if it is about a message
  of one's own: 19 to 24 %, which is the reactions, edits and deletions.
- **A call drew five times a second.** The levels of the voices arrive
  that often and are never twice the same, and each built the window
  again: 4.9 frames a second in a call where the speaker changes every
  second, 10.0 % of a core. Only who speaks is drawn: 1.0 frame a second,
  6.8 %, of which 4 are the sound and 2 the connection.
- **Messages elsewhere drew.** A message for a channel that is not on
  screen, or for another server, built the window again. Now only if a
  mark beside a channel or a server changed with it: in the busy channel
  at two messages a second, with a third as many going elsewhere, 3.1
  times a second instead of 4.1.
- **Memory that was freed stayed.** After a call with a share the program
  held 243 MB where it had held 197 before it, and 320 MB after four
  more: not a leak of its own (calls alone leave nothing, and alone in a
  call six shares stop at 253 MB), but the allocator keeping what the
  share's thread had freed. The program now asks it to give that back a
  few seconds after a share, a call, the start and a channel that was
  left: 165 MB after the call, 172 MB after four more, and 166 MB with
  the long history open where it was 197. After the start the script
  shows no gain (153 and 159 MB, within what two runs differ by); alone
  on one small server the same call gives back 21 MB of 150.
- **A picture that arrived waited to be shown** until something else
  made the rows anew. It is shown when it arrives.

### Watching screens, and what was done

The table above was measured after these changes; before them, on the
same machine and by the same script (`MEASURE_ONLY=watch`), the program
needed:

| | before | after |
|---|---|---|
| the browser's screen, 1280 × 720 at 30 | 158 % | 100 % |
| 1920 × 1080 at 30 | 190 % | 109 % |
| 1920 × 1080 at 60 | 204 %, 24 frames drawn a second | 181 %, 55 |
| two screens | 127 % | 71 % |
| six screens | 209 %, 16 frames a second | 120 %, 54 |
| one filling the screen | 249 %, 14 frames a second | 184 %, 17 |

Before, each picture was converted to blue-first BGRA at its full size
into a new buffer of its own, gone over once more to turn it red first,
handed to Rune, copied by Rune into its atlas, hashed by Rune whole to
find what changed, and drawn smaller with four texels a pixel. Pictures
that came faster than the window drew were all converted, and replaced
unseen.

- **A picture is made at the size it is drawn.** The tile says where it
  is laid out and at what scale; the decoder's planes go straight to
  red-first RGBA at that size, averaged where it is smaller
  (`schatter_video::Yuv::to_rgba`), in one pass. 1920 × 1080 drawn at
  800 × 450 is converted, copied and hashed as 800 × 450: a sixth.
- **Rune draws it pixel for pixel**, from the nearest texel: one texel a
  pixel where it took four.
- **Pictures the window has not caught up with are not made.** A picture
  is made once the window has drawn a frame since the last one; the
  others are decoded (the next frame builds on them) and dropped. At 60
  a second the window now draws 55 frames where it drew 24, since it no
  longer waits behind conversions it would never show; six screens draw
  54 frames where they drew 16. A screen in no view (another channel's
  chat) or behind a covered window gets a picture once a second.
- **The buffer goes back and forth** between the decoder and Rune
  (`Pixels::replace`): a screen that plays allocates nothing.
- **The conversion itself** is written so that the release build, which
  checks overflow, adds whole rows at a time: 1920 × 1080 to 1280 × 720
  takes 8 ms where the first version took 14 (`cargo test --release -p
  schatter-video -- --ignored how_long`).

The trace says for each screen once a second what was made of it
(`TRACE made`: pictures decoded, the size made, the time it took, and
how many were dropped because the window had not drawn or did not show
the screen); `stage.rs` tests the dropping, the sizes and the buffer, and
`tests/e2e.rs` that a screen is made no larger than it is shared.

### What remains slow or large

- **Watching a screen without a graphics card: about a third of a core**
  (1280 × 720 at 30: 34 and 36 % in two runs), where it took 100 % when
  the tables above were measured and 84 to 88 % just before Rune's painter
  was changed. Chromium's 60 % is the earlier measurement, not taken
  again. `RUNE-CHANGES.md` has the measurement (`MEASURE_ONLY=watch+quiet
  MEASURE_WEB=0`, the program alone), each build run two or three times
  (the third run of "before" came from another machine of the same kind
  and is the odd one out). The last column is one run more, on the tree
  as it is kept (the three changes on the newer program, with AV1 films),
  the same way and on the same kind of machine:

  | | before | now | now, run again |
  |---|---|---|---|
  | 1280 × 720 at 30 | 88, 84, 70 % | 34, 36 % | 32.5 % |
  | 1920 × 1080 at 30 | 93, 90, 77 % | 46, 47 % | 41.7 % |
  | 1920 × 1080 at 60 | 160, 159, 140 % | 72, 77 % | 70.9 %, 61 frames a second |
  | two screens of 1280 × 720 | 58, 59, 48 % | 33, 37 % | 33.6 % |
  | six screens of 1280 × 720 | 98, 96, 78 % | 57, 66 % | 60.7 % |
  | 1920 × 1080 at 30 filling the window (1600 × 1000) | 154, 154, 193 % (19, 20, 30 frames a second) | 80, 87 % (30, 30) | 75.2 % (32) |

  Idle (0.2 %), the busy channel (4.8 %), the call (7.5 %) and the long
  history (4.0 s of processor) cost in that run what they did before.

  **Under Wayland the same measurement** (`MEASURE_DISPLAY=wayland
  MEASURE_ONLY=watch+quiet MEASURE_WEB=0 ./measure.sh`: the program a
  native Wayland client of a headless Sway with the pixman renderer, an
  output of 1600 × 1000, no `DISPLAY` set, so no X to fall back on; no
  graphics card; the same four cores of a Xeon at 2.1 GHz), one run on
  X11 and two on Wayland of one and the same build, the tree as it is
  kept, one after the other (so the X11 column here is another run than
  the one above it, and 27.6 % is not that run's 32.5 %):

  | | X11 (MIT-SHM) | Wayland, first run | Wayland, second run |
  |---|---|---|---|
  | 1280 × 720 at 30 | 27.6 % | 28.2 % | 30.9 % |
  | 1920 × 1080 at 30 | 34.7 % | 34.5 % | 38.4 % |
  | 1920 × 1080 at 60 | 58.5 % (59.4 frames a second) | 62.7 % (59.0) | 66.4 % (58.5) |
  | two screens of 1280 × 720 | 28.1 % | 30.0 % | 32.7 % |
  | six screens of 1280 × 720 | 49.1 % | 51.5 % | 59.8 % |
  | 1920 × 1080 at 30 filling the window (1600 × 1000) | 64.5 % (30.4 frames a second) | 60.0 % (30.3) | 67.4 % (30.3) |
  | idle | 0.2 % | 0.1 % | 0.1 % |
  | the busy channel | 4.1 % (9.9 frames a second) | 3.4 % (4.5) | 3.2 % (4.1) |
  | the call | 6.9 % | 6.3 % | 6.7 % |
  | memory after start | 140 MB | 162 MB | 163 MB |
  | memory watching 1280 × 720 at 30 | 170 MB | 198 MB | 198 MB |
  | memory watching six screens | 291 MB | 299 MB | 300 MB |
  | memory with the window filled | 299 MB | 309 MB | 304 MB |

  Wayland costs about what X11 costs, and a few points more at most sizes
  (2 to 7 on the average of its two runs, the filled window 1 less), which
  is about the spread between two runs of one build (six screens: 51.5
  and 59.8 %); every size draws the pictures it is sent (30 frames a
  second, 59 at 60), and the filled window draws all 30 as on X11. The
  threads are the same as on X11 to within a point or two (1280 × 720 at
  30, the run again: the decoder 14 %, the window's thread 6, Rune's
  painting threads 5, the sound 4, the network 3; six screens: 36, 11, 6,
  4, 3, the filled window 37, 9, 14, 4, 3), so the decoder is the largest
  part there too, and what Rune's two changes act on (the painting
  threads) is the same size as on X11. Wayland shows 5 to 29 MB more
  than X11, 22 of them already after the start, and those 22 are where
  they were looked for (`/proc/PID/smaps` of both runs after the start,
  the program's own mappings by kind; PSS 163.0 and 140.0 MB, resident
  set 173.1 and 166.8 MB): 6.3 MB are real and 16.7 are how PSS counts.
  Real: the window's frames. On Wayland they are a pool of three
  `wl_shm` buffers of 1600 × 1000 × 4 bytes (`/memfd:rune-frame`, 18.8 MB
  mapped, 12.5 MB touched); on X11 the window under openbox is smaller
  (about 1400 × 880 on the 1600 × 1000 screen, not the whole screen as
  under Sway) and its frames are one MIT-SHM image (4.7 MB), so the two
  runs do not have one window size, and that is 7.8 MB of the resident
  difference. Counting: libLLVM (the software Vulkan driver `wgpu` loads
  without a graphics card) is 46.8 MB resident in the program on both,
  40 MB of it clean file pages; on X11 36.6 MB of those pages are also
  mapped by the X server (Xvfb), so PSS gives the program half (28.6 MB)
  and on Wayland, where Sway does not map them, all (46.8), which is
  17.8 MB of the PSS difference; the shared-memory image of X11 is
  halved the same way (2.4 MB against 8.1). Heap, anonymous memory (41.9
  and 42.1 MB), the program's own code (36.6 MB) and the fonts are the
  same on both. So the program's own memory is the same on both, up to
  the larger window and its three buffers on Wayland. (The 46.8 MB of
  libLLVM is a cost of its own on a machine with no graphics card; it is
  clean file pages that the system can drop.) It was not run before the Rune changes (there is no such build
  kept), so what the changes gained on Wayland is not measured: only that
  the program as it is kept costs about what it does on X11, where they
  gained a half to two thirds. On Wayland only the first and the third
  change apply (frames already go to the compositor as `wl_shm` buffers),
  so this is also what those two do without the second. Proof it ran
  there: Sway's tree shows one window, shell `xdg_shell`, app id
  `schatter-native`, pid the program's, 1600 × 1000; the program's
  environment has no `DISPLAY` and no X socket is open; its frames are
  a `rune-frame` memfd (the pool of `wl_shm`) and the work is on
  `rune-cpu-paint` threads, `measure.sh`'s breakdown. Not the same as on
  X11: the long history took 12.6 s and 5.9 and 6.2 s of processor in the two runs
  (X11: 8.5 s and 3.8 s), because the wheel is a virtual pointer's here
  (`wayland-input.py`), 40 notches and a pause a time, not xdotool's
  clicks, and the busy channel drew 4 frames a second where X11 drew 10;
  the history is not a number to compare, and the frames are explained:
  messages are not late on Wayland. With `--trace` and a stamp on each
  line (a stand-in program that timestamps the lines on their way, and a
  line per frame printed for the test only, not kept), a message in the
  busy channel is drawn 0 to 11 ms after the program traced it on
  Wayland (median 8 to 9 ms) and 6 to 11 ms on X11, the same, and the
  count is made of the frames that follow it: one or two each way. What
  X11 draws more is a train of 5 to 7 frames, 19 ms apart (the window's
  timer), after a message when the pointer stands over the message list,
  where the pointer is parked at 800, 450 for the whole scenario: the
  rows move under it, the row it is over changes, and its fill and
  toolbar change in steps. With the pointer parked off the list the same
  X11 run drew 2.8 frames a second (Wayland 4.4); with it over the list
  8.8 (9.9 in the measurement above; Wayland 4.2 to 5.2 in five runs). So the 10 against
  4 is the pointer, not the messages. That Wayland drew no such train
  (a move to another row was one frame, 4 ms after the move, in five of
  five tries) was a fault, Rune's, and it is fixed in the copy (its
  change 4): a window drawn on the CPU that was still moving after a
  frame it sent to a Wayland compositor asked for no next frame, leaving
  it to the compositor's frame callback, which paces only a redraw that
  is asked for. The fade stopped after its first step and went on at the
  window's next wake, its clock once a second, where it jumped to its
  end; so a row the pointer had left kept its fill and toolbar, part
  faded, for up to a second (the toolbar seen 700 ms after a move in one
  of four screenshots). `tests/hover.rs`, run by `wayland.sh`, moves a
  virtual pointer over the list 47 times and compares the screen a
  second after each move with what it should be: before the fix 5 to 7
  were wrong in each of five runs, three of them with Rune from git
  without the copy (so not the copy's other changes), after it none in
  five, and a move draws about ten frames where it drew about four. The
  Wayland numbers above were measured before the fix. Measured again
  with it (a new build, on a day when the machine was slower: X11 once,
  then Wayland twice), the busy channel draws 11.9 frames a second on
  Wayland both times, as X11 does, and every size still gets its frame
  rate; in per cent of a core, X11 and then Wayland's two runs: 34, and
  36 and 37, for 1280 × 720 at 30; 42, and 46 and 47, for 1920 × 1080 at
  30; 69, and 73 and 90, at 60; 58, and 68 and 71, for six screens; 75,
  and 72 and 78, filling the window. So Wayland costs some points more
  than X11 (two to five for one screen at 30, about ten for six), which
  X11's shared memory and Wayland's larger window may each be part of;
  the 90 is one run, with the frames drawn the same (58 a second), and
  was not explained. The start (a window in 24 ms, usable in 72)
  is Sway's tree asked, not X's.

  Rune's `rune` and `rune-image` are built from a copy
  (`../third_party/rune`) with three of the four changes this section
  named before as what would need a change in Rune: an opaque image drawn
  pixel for pixel is copied into the frame a row at a time; on X11 a
  frame goes to the server through shared memory (MIT-SHM) where the
  server has it, not the socket; and a picture that changed repaints only
  the tiles over the rows that changed, found by comparing each row as
  the atlas copies it, not by hashing every texel each frame. A fourth,
  drawing a picture from its own buffer instead of copying it into Rune's
  atlas, was tried and not kept: it gained a few points, inside the
  spread of the runs but for the filled window, and it changed what
  `Pixels::replace` hands back and when. (The copy also carries a fix of
  Rune's own, its change 4: the Wayland frames above.) What remains
  slow: the decoder and the conversion to RGBA (OpenH264, `schatter_video`) are now the
  largest part (in the run again, 14 of 32.5 % at 1280 × 720, 39 of
  70.9 % at 1920 × 1080 and 60 a second and 42 of 75.2 % for the filled
  window, where Rune's painting threads took 5, 11 and 16 %); and a
  screen where every row changes each picture (a film, a page scrolled)
  gains nothing from the third change and costs what it cost after the
  second. With a graphics card none of this is on the processor; that was
  not measured (see "Not tried").
- **Sharing: 67 %**, 46 of them the share's thread (capture and
  encoder), which was measured here and not changed.
- **The hour in three minutes: 40 %.** 17 messages a second is no channel
  anyone reads; each still draws its frames (some 40 a second), and a
  reaction, an edit or a deletion makes all rows anew (about 9 ms at
  2000).
- **Scrolling a long history takes 9.5 s for 3000 messages**, and the
  processor is not what it waits for: the server hands out 50 messages a
  request and eight requests a second after the first twenty.
- **151 MB after start**, of which some 65 are the processor standing in for a
  graphics card.
- **Not looked at:** what Rune keeps of glyphs (the memory of the hour
  says it does not grow with messages in Latin script and a few emoji;
  other scripts were not tried), and anything on Windows.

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
- **Windows, by a person.** Nobody has started this program on a Windows
  desktop. What a script used under Wine and what the tests did on
  GitHub's runner is under "How it was tried". Neither shows:
  - **the window on a graphics card**, and on more than one monitor;
  - **sharing from a desktop**: several monitors in one picture, the
    pointer drawn from DXGI's shapes, a capture made again after a display
    change, sleep, a GPU reset or the lock screen, and the fall from one
    way to the next. The yellow border is asked away and has no setting;
  - **the screen's sound** (WASAPI's process loopback, and the loopback of
    the whole output it falls back to): Wine refuses it and the runner has
    no sound device, so it has run nowhere. `crates/share/tests/loopback.rs` and the
    ignored test in its `src/process_loopback.rs` are for a real Windows;
  - **the microphone and the speakers** through a real driver;
  - **the encoder on the card** (nor on Linux): `docs/testing.md` says what
    to run and to look for on a machine with one. What is not caught is a
    card that passes its trial and later hands back a valid stream of
    something that is not the screen. The copy and the decoding of every
    frame cost some 4 to 6 ms at 1920 × 1080, so that a card saves the
    processor time for text and hardly any for games and video; that is
    paid until cards have been seen to work. A card that writes Main or
    High, although asked for constrained baseline, is not used;
  - **Media Foundation's encoder in software in a card's place** (the
    workflow's Windows job installs the feature it needs and requires that
    test): it passed with an earlier way of asking Media Foundation, and
    has not run with this one;
  - **an update** through the installer (`/S --updated`) outside Wine;
  - **the tray, a toast's click, the keys and the taskbar's flash**, as in
    the list below. (Under Wine an icon shows only in an XEmbed tray, and
    a second start runs beside the first, as Wine makes a second pipe where
    Windows refuses it: `packaging/wine/first-pipe.c`.)
- **Windows' desktop** (toasts, tray, taskbar flash, keys). Written from
  the systems' documents and Rune's code, and tested as far as a machine
  can see it. **To try on a real Windows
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
      toast's mark too. The window is sharp on both, takes the other's
      size when it is moved from one at 100% to one at 150% and back, and
      a click lands where it is drawn on each (the manifest declares
      PerMonitorV2: Task Manager → Details → "DPI awareness" says "Per
      monitor (v2)"). A second user account has its own identity (it is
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
- **The chat's sound and GIFs on a real sound card and screen.** A sound
  was played through the null device and a GIF's frames were checked as
  numbers; that they sound and look right on a real card and display was
  not seen. A sound longer than a few seconds was not listened to.
- **VP8, VP9 and the new sounds from real devices.** VP9 was checked to
  the byte against libvpx on a stream ffmpeg made, AV1 against dav1d on
  six streams ffmpeg made with libaom, SVT-AV1 and rav1e (not on the
  Argon or libaom test vectors, nor on films from phones, browsers or
  screen recorders), VP8 is the decoder of
  the screens; the sounds and films of the tests are ffmpeg's (Vorbis,
  Opus, FLAC, PCM, MP3, AAC, fragments). Films a browser records
  (MediaRecorder's WebM, which has its keyframes far apart and no
  index), sounds from phones' recorders and long FLAC albums were not
  tried, nor how the skip to a keyframe looks on a 1080p VP9 film.
- **Films on a real sound card, and long ones.** A film was played in the
  window under Xvfb with the null sound device (`tests/look.rs`: 25
  pictures a second counted, paused, shown large), and films made by
  ffmpeg were decoded through in the tests. That picture and sound stay
  together was measured against the mixer's clock, not seen and heard;
  films from phones (iPhone, Android), from OBS and from screen
  recorders, long ones, 4K ones and seeking in them were not tried.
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
- **The packages on Windows, by hand:** the installer with its pages, in
  English and in German, and what it says when the program runs; the
  entries in the Start menu and on the desktop with their icon; "Installed
  apps" listing it with version, size and publisher, and uninstalling from
  there; SmartScreen's warning for an installer without a certificate;
  `sign.ps1` with a real certificate.
- **The rpm on a system with rpm**, and the deb on Debian 13.
- **Smaller things.** Moving over from a desktop app a person used (it was
  tried on folders Electron 44 wrote). Caps Lock as the key to talk on a
  real X11 desktop or on Windows, and a modifier alone under Wayland and on
  Windows. Linux's file dialog through a real desktop's portal. A
  moderator's mute from another person, as the voice panel shows it. "Try
  now", "Remove from list" and Dismiss, pressed. A share in VP8 watched in
  Firefox, or sent from Windows. A notification that takes the place of
  another on Windows (the toast's tag and group).

`docs/testing.md` → "The native client" is the list to go through by hand.
