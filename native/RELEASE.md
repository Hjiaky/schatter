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
and its words in English and German, and most of what the web client can
do (what it cannot is under "What it does not do yet"). It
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
- **Notifications.** On a Linux desktop, per server and channel as on the
  web (all, mentions, nothing), with or without the text. A click opens
  the channel. The window's title counts mentions. On Windows there are
  none yet.
- **Moderation and administration.** Invites (made, listed, revoked),
  roles, time-outs, kicks and bans with reasons, the audit log. Channels
  made, renamed, reordered and deleted, with who may see and do what in
  each (groups and their access). The server's name, icon and who may
  invite.
- **Voice.** Joining and leaving, mute, deafen, who is in which channel
  and who speaks. A volume per person. The microphone and speakers of
  one's choice, also changed in a call that runs: the call goes on. A
  device that is unplugged in a call is made up for by the system's
  default one, said once, and gone back to when it is there again. Push
  to talk on a key of one's choice, while the window is
  in front, as in the web client. Tones for joining,
  leaving, muting and deafening. A test of the microphone in the settings: its level,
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
  (WASAPI's loopback), as the desktop app does on each. On Linux the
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
- **The desktop.** On Linux a tray icon (show, mute, deafen, leave, quit)
  that the window can be closed into. Keys that mute and deafen while
  another program is in front.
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
    the compositor's place, since a compositor needs a GPU to hand the
    portal a screen.
  - its window is drawn as a native Wayland client (no X) into a headless
    Sway, read back with grim.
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
  screen's sound (WASAPI's loopback) is refused by Wine; `tests/loopback.rs`
  is for a real Windows. The Windows CI job is written to do the rest on a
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
- **The workflow** `.github/workflows/native.yml` has never run: GitHub
  starts it by hand only once it is on the default branch, or with a tag
  `native-v0.1.0-rc.2`. Everything it runs on Linux ran here; its Windows
  job has not run anywhere.

`docs/testing.md` → "The native client" is the list to go through by hand.
