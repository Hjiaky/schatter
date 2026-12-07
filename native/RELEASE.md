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
and its words in English and German, and most of what the web client can
do (what it cannot is under "What it does not do yet"). It
runs on Linux (X11 and Wayland) and is built for Windows. It is here to be
tried on real desktops. What the tests could not reach is under "Not
tried", and that list is what stands between this and 0.1.0.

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
  again only when asked to.
- **Text.** Formatting as on the web (bold, italics, code, code blocks,
  quotes, spoilers, links), held to it by one list of 829 texts that both
  clients read (`client/scripts/markup.vectors.json`, written from the web
  parser; the web check fails where the file is stale, and the native
  tests where the two read a text differently). Replies, mentions with a list to pick from
  (`@everyone`, `@here` where allowed), reactions with an emoji picker
  (its search, the ones used last and the quick ones, and every group, as
  on the web, each with its name as its tooltip and its accessible name),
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
- **People.** The members list with roles and who is online, guests
  folded at its foot where the server tells them from members, a card for
  each, direct messages (and who may start one), blocking, a picture of
  one's own. A server is told that one does something (a key, a click),
  twice a minute at most, so that others see for how long one has been
  idle. A poke from the card asks someone for their attention, with
  a line of why; one that arrives knocks twice, stands at the top of the
  window until dismissed and, with the window in the background, is a
  notification (where the server has pokes; at most four shown per server,
  and one sound and notification every two seconds).
- **Notifications.** On a Linux desktop, per server and channel as on the
  web (all, mentions, nothing), with or without the text. A click opens
  the channel; on Windows there are none yet. The window's title counts mentions. While the window is in the
  background its title blinks (`● New activity`) for what the settings
  list under "Blink the taskbar icon": someone joining one's voice channel,
  a direct message (not one that is set to notify about nothing), a poke,
  someone sharing a screen or leaving. The first three are on, as on the
  web, and it stops when the window is in front again.
- **Moderation and administration.** Invites (made, listed, revoked),
  roles (making someone a member in good standing, or a guest again,
  among them), time-outs, kicks and bans with reasons, the audit log in
  the web client's words, read on past entries one is not shown.
  Channels made, renamed, reordered and deleted, with who may see and do
  what in each (groups and their access, deleting others' messages among
  it). The server's name, icon and who may
  invite.
- **Voice.** Joining and leaving, mute, deafen, who is in which channel
  and who speaks. A volume per person. The microphone and speakers of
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
  silenced ends. The volume is a slider from 0 to 100 %. One's own sounds
  are as many as the role keeps (the add button goes when they are all
  used, the ones past that are dimmed and say why). A file that is no sound
  and one that is too large are told apart, and a name for a server's sound
  is cleaned and held to what the server takes (empty, longest, hidden
  characters) before it is sent, in the web client's words.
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
- **Settings.** The web client's pages, control for control: the name
  (what a server would refuse is said before it is sent), the picture,
  the identity; the microphone, its gate, the test, the tones, keys that
  work in other programs (a key that cannot be used is said to be so);
  screen sharing, with what a share sends right now; notifications, also
  for reactions to one's own messages, and what makes the window ask to
  be looked at while it is in the background (someone joining or leaving
  the call, a direct message, a poke, a share starting: its title
  blinks, as a browser tab's); the language, themes and accent, faces,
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
  answer under the keys when it is asked. The ring around what has the
  keys is the web client's, two pixels of the accent.
- **The desktop.** On Linux a tray icon (show, mute, deafen, leave, quit)
  that the window can be closed into. Keys that mute and deafen while another
  program is in front.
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
  watch each other's screens (`interop.sh`, against Chromium, 20 checks).
- **Packages.** What the desktop app is released as, an AppImage and a
  Windows installer for the current user, and beside them a tarball, a
  deb and an rpm for Linux and the Windows program alone (`native.yml`,
  README → "Packages"). Each Linux package brings the desktop entry, the
  icon in eight sizes and the metainfo; the deb and the rpm name the
  libraries. The Windows program and installer carry icon and version;
  the installer makes an entry in the Start menu and on the desktop,
  uninstalls, and can be run without a window over a running program
  (`/S /RUN`), which an update needs. With them come `SHA256SUMS` and
  `schatter-native-<version>.json`.

## What it does not do yet

`INVENTORY.md` goes through the Electron client, every component of
`client/src` and every function of `desktop/*.js`, and says for each
thing whether this program does it, with the place in both. Of some 1100
things it does about two thirds; the rest is here, what a person would
miss most first. "In work" is what another change under way builds; the
line says what there is today.

Whole parts:

1. **The inbox and direct messages** (in work). No bell and no list of
   what was missed; no "New message", no archive. A conversation is
   started from a member's card and found in the sidebar.
2. **Pictures and media in the messages, the picture viewer, the text of
   a voice channel** (in work). Pictures show small and open large,
   without zoom, stepping or download in the viewer; audio and video are
   files to download; a voice channel has no text and no stage.
3. **Notifications on Windows.** There are none.
4. **A person's card opens from the list of members only**, not from a
   message, a mention, a voice channel or a poke, not by right click or
   on hover. It has no picture, role, group colours or line of what the
   person does now.
5. **One instance, the tray on Windows, zoom, the plain-http rule, the
   system's certificates** (in work). A second start is a second program
   on the same files. The tray is Linux only; closing into it minimises
   the window and says nothing the first time. Ctrl + and Ctrl - do
   nothing. An `http://` address is connected to as typed.
6. **Updating itself, the changelog, taking over from the Electron app**
   (in work). A newer version that a server offers is a link that opens
   in the browser. Nothing is read from the Electron app's profile.
7. **Roles and guests, who reacted, the composer's limit, the audit
   log** (in work). No guests group, no making or unmaking a member, and
   taking a role away makes a guest where the server has members. Who
   reacted is a number. The line to write in stops at 4000 characters
   without a count. The audit log shows two kinds of entry as their keys
   and an unknown one as the server wrote it.
8. **Cases, the collection and skins** (in work). Nothing of them.
9. **Pasting a picture or file** into the line to write in.
10. **The taskbar icon does not blink** when someone joins, writes
    directly, pokes, shares or leaves, and the settings have no switches
    for it.
11. **Encoding on the graphics card** (VA-API, in work), and **Windows**
    as a whole: built, never run there (capture and packaging in work).

Smaller, in the parts that are there:

12. **Connecting.** A server that stays away is tried for ever, where
    the web client stops after eight tries and says to check the
    address. Someone kicked or banned is connected again by itself.
    While a lost connection is tried again there is no "Try now", and
    only a server that is connected can be taken off the list from where
    its state is shown. A refused invite is not said to be invalid. What
    goes wrong when connecting is said in English.
13. **Notices show only under an open channel.** Without one, why a call
    ended is not seen; there is no lasting "Voice unavailable".
14. **A server without `read`** has every channel unread after each
    start. **A server from before signed actions** cannot be
    administered from here.
15. **What the server refuses is lost:** an edit, an ephemeral message.
    Names (one's own, a channel's, a server's, a group's) are not
    checked before they are sent, and are cut at 32 and 48 characters
    whatever the server allows.
16. **Games.** While one waits at a table nothing shows who is there,
    and there is no "Leave the table"; a lost connection or a missed
    message ends the game (nothing catches up yet); someone who joins
    after the players watches only from what arrives after them, and
    stops at the first gap; no result posted; pool has no clock per
    turn, and Schrottdrift's is the players' own. Why a game ended is
    said in English.
17. **Screens.** What the watchers can show is not followed: someone
    who cannot show H.264 sees nothing. The Share button does not look
    at the permission to share, and the mute button still switches while
    one is silenced. One's own share cannot be opened large and does not
    say who watches. No one button puts all screens on the full screen.
18. **The chat.** "Jump to present" shows after a jump, not when only
    scrolled up. A selection does not span messages. Two people of one
    name are not told apart. `@everyone` and `@here` count when typed,
    picked or not. The same file attached twice fails the message. No
    narrow layout.
19. **The settings.** No notifying of reactions, no "Show less motion".
    An accent of one's own is at most half as strong as the web
    client's, picked from 24 hues and five strengths. The voice gate's
    threshold has eleven steps. A key the system refuses for mute or
    deafen is kept and the one before lost. An identity file that cannot
    be read ends the program without a window.
20. **The dialogs.** A channel's settings lack "manage messages", and
    the access defaults lack speak and share; saving a channel always
    sends its name and topic. Enter does not confirm, save the server's
    settings or make a group. An invite link is not handed out again
    while it is good.
21. **The file browser** takes no dropped files and cannot turn its
    order around; a guest cannot act on other guests' files.
22. **The soundboard** is not lit while a sound plays, says nothing when
    it cannot play, and goes no quieter than 10 %.
23. **A channel is held 2000 messages at a time**: scrolling back past
    that lets the newest go and pages them in again on the way down,
    where the web client keeps all it loaded. Both reach the first
    message.

## Where it differs

Smaller things, where what is there differs:

- **Access lists**: where a channel has no list of its own, the dialog
  says who may by default, not what the server's own default list says.
- An entry of the audit log nobody signed says "not signed: only the
  server says so", where the web says "not signed".

And where they differ otherwise:

- A link's host is read by the `url` crate (the WHATWG parse a browser's
  `new URL` follows) and shown as the browser goes to it, as before; the
  two can still disagree on a host that a newer or older Unicode table
  maps differently. The one-line preview of a message (notifications) says
  such an address as it is shown, where the web client's says it as typed.
- The text of a message has no strike-through, headings, lists, emoji
  codes (`:name:`), channel or role mentions, big emoji-only messages,
  skin tones or custom emoji in either client: the web client has none of
  them, and the server and the core have no custom emoji, so there is
  nothing to match. What they would need is a change of the protocol and
  of `client/src/lib/markup.ts` first (their vectors then follow).
- A mention's name is drawn isolated from the text around it, which the
  web client does not do. A name that a server made up and that holds a
  direction override cannot turn the words after it around.

- A channel is held 2000 messages at a time: scrolling back past that
  lets the newest go and pages them in again on the way down, where the
  web client keeps all it loaded. Both reach the first message.
- Settings: the picture behind one's card and the cases (the server's
  switch, giving cases) are not here; the gate's level is one of eleven and its hint says what to look for,
  where the web says what the gate hears (LOOK.md); the patch notes are
  shown as plain text and count by the desktop app's versions; the
  graphics card is not asked to encode. A group's colour is one of eight,
  a server's sound slots are stepped, not typed.
- Keys: nothing zooms the window, and a picture opened large has no keys
  of its own (next, previous, zoom). Closing a menu with Escape does not
  hand the keys back to what opened it. The web client has no shortcuts
  of its own; the ones here (README) are this program's.
- Neither updates itself. As the desktop app does, it says when a server
  it is on hands out a newer release of it (servers list the native
  client's packages beside the desktop app's), and the link opens in the
  browser.
- The taskbar icon does not blink: Rune gives a program no way to ask the
  desktop for it, so the window's title blinks instead (it is the tab's
  way on the web, and a taskbar shows the title).
- A sound of the soundboard that plays keeps the volume it began with; the
  slider's new value is taken by the next one (the web client changes it
  at once).
- Deafened, a game's sounds are silent (the web client plays them all the
  same).
- Games: pool and Schrottdrift; a
  lost connection or a missed message ends the game (nothing catches up
  yet); someone who joins after the players watches only from what
  arrives after them, and stops at the first gap; no result posted; pool
  has no clock per turn, and Schrottdrift's is the players' own. The web client plays the same pool at the same tables,
  and switches them on and off.

- Packages: none for macOS (the desktop app has none either, and the
  program was never built there); x86_64 only; nothing is signed unless
  a Windows certificate is given to the workflow; no `schatter:` link
  and no start with the desktop (the desktop app has neither). The
  Linux packages are built on Ubuntu 24.04 and need its glibc (2.39) or
  a later one, where the desktop app's AppImage runs on older systems.
  The deb names its libraries as Debian 13 and Ubuntu 24.04 do.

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
  window: formatting, replies, reactions, the settings (their pages with
  the arrow keys, a switch with Space, an accent picked with Return and
  moved with the arrows, all kept in `settings.json`), a second server, an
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
- **The packages on Windows.** On a real Windows, by the workflow's
  Windows job or by hand: that the program's properties show its name,
  version and icon (the resources are compiled by `rc.exe` there, here by
  `windres`); the installer with its pages, in English and in German,
  and what it says when the program runs; the entries in the Start menu
  and on the desktop with their icon; "Installed apps" listing it with
  version, size and publisher, and uninstalling from there; `/S /RUN`
  over the real program (the job does this); SmartScreen's warning for an
  unsigned installer; `sign.ps1` with a real certificate.
- **The rpm on a system with rpm**, and the deb on Debian 13.
- **The workflow** `.github/workflows/native.yml` has never run: GitHub
  starts it by hand only once it is on the default branch, or with a tag
  `native-v0.1.0-rc.2`. Everything it runs on Linux ran here; its Windows
  job has not run anywhere.

`docs/testing.md` → "The native client" is the list to go through by hand.
