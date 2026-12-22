# Not released yet

- **A share starts slow and no longer stays so.** The bit rate of a share
  that began on a slow connection could not rise above what it began
  with: OpenH264 refused every rate above the first, and the refusal was
  only a line in the log. The rate now rises with the connection
  (`crates/video/tests/encoders.rs`).
- **Sharing costs less time.** The processor's encoder works on up to
  four threads, and what reads and draws pictures uses AVX2 where there
  is one. On four cores at 2 GHz, before and now, milliseconds a picture:
  encoding 1080p 10.7 and 7.5; a 4K screen made 1080p 12.9 and 4.4; the
  colours of 1080p 3.6 and 1.3. *Games and video* is encoded as moving
  pictures now, not as text.

- **On Windows itself, for the first time** (GitHub's Windows runner):
  the program's tests pass there, toasts, the tray and the identity among
  them. Three faults that Wine had not shown were found and mended. A
  toast made after the thread of the last one had ended crashed the
  program: Windows' runtime was set up per thread, and the process lost
  it when the last of those threads ended; it is now kept for the
  process (`CoIncrementMTAUsage`). Git turned the line ends of the test
  files from Electron's storage into Windows' ones; they are kept as
  bytes now (`.gitattributes`). A second start that came while the first
  window was still being made was taken for one after the program had
  ended: that start and every later one went to a new process instead of
  the window that was open. It now waits for the window (the Rune copy,
  `RUNE-CHANGES.md`).

- **Sharing the screen under Wayland no longer kills the program on
  current desktops.** PipeWire 1.6 maps a buffer only as far as the
  producer marks it readable or writable, and `xdg-desktop-portal-wlr`
  0.8 marks its buffers neither (`flags = 0`, then mappable): the mapping
  the program asked for (`MAP_BUFFERS`) had no access at all, and the
  first frame read from it ended the program with SIGSEGV (Ubuntu 26.04:
  Sway 1.11, `xdg-desktop-portal-wlr` 0.8.1, PipeWire 1.6.2). The stream's
  buffers are no longer mapped; memory in a file (`MemFd`) is read from
  the file (`pread`): a buffer that is no file, is shorter
  than it says or is shortened while it is read is a frame left out, and
  a stream with no frame that can be read ends the share in words after
  10 seconds ("the shared screen sends no pictures"). Memory within the
  buffers' own block (`MemPtr`, which PipeWire allocates for GStreamer's
  sink, `wayland.sh`) is read where it is, as before: PipeWire maps that
  block readable and writable whatever the buffer says, and its server
  holds each such buffer to the block.
  `wayland-share.sh` says how each probe ended (its exit status, and the
  signal that killed it).

- **Cases move as on the web.** A picture out of a case has what its
  tier lays over it and moves (`SkinBand.svelte`): a gloss that follows
  the pointer (from the green tier up), foil that drifts slowly from one
  side to the other and back and follows the pointer while it is on the
  picture (purple and gold, but metal), and the stars of a gold item
  twinkling, each in its own time. On the strip the mark jumps at each
  tile that passes it, the crate squashes and stretches unevenly as it
  opens, and every tile shows its own picture: the strip is thrown when a
  case is asked for, and its pictures are made while the server answers,
  each first at a quarter of its size each way (resvg takes up to 200 ms
  for a misty finish at the strip's size, and some sixteen times less at
  that), in the order they come by, then the ten that pass slowly at the
  end and what follows them at their size; all within the painter's
  bounds (32 waiting, 128 kept). None of it builds the window again
  (Rune's live values, set by the pointer and by one tick of the window
  ten times a second); nothing moves while the window is behind others
  or with less motion, and nothing wakes the window when no such picture
  is in view. What that costs is under "What it costs".
- **A film's controls are a browser's.** They show while the pointer
  moves over a film and for 2.5 s after, and always while it is held or
  a menu of them is open; they fade as a browser's do. A menu (the button
  with three dots) offers a browser's speeds, 0.25 to 2, and the sound
  keeps its pitch at each (stretched on the film's thread, WSOLA: pieces
  of 40 ms laid over each other where they are most alike; 1.3 % of a
  core of the machine below, at any speed). The large view makes the window full screen; Escape, F or its
  closing make it a window again (one that was full screen before stays
  so). The keys are a browser's player's: Space (and K) plays and
  pauses, ← → go five seconds, ↑ ↓ make it louder and quieter, M turns
  the sound off and on, F shows a film large and full screen and back;
  in the large view, and on a film or its controls in a message. In a
  message narrower than 400 points a film's volume is its button alone,
  as a browser's shows the slider only under the pointer there.
- **Three files of the chat play at once**, sounds or films, each on a
  track of the mixer and a thread of its own; a fourth takes the place of
  the one that started longest ago, and stopping one stops that one.
- **The last rows of the inventory.** A share on a server that does not
  rank codecs (no `codecs`) starts in the first codec of the server's
  offer that the program sends (VP8 there), as a browser sends it when
  the web client leaves the order to it: such a server never says that a
  viewer cannot show H.264. The core tells which one that is with the
  slots (`ScreenReady::first`). A person's card stands right of them,
  else left, else below or above, as the web places it. A person's row,
  a voice occupant, a poke's face and a message's author say to a screen
  reader that they open a card, a conversation's row and an inbox entry
  that they open a menu (`aria-haspopup`; Rune has it, and passes it to
  AccessKit). The file browser shows a notice inside itself; why a
  server's picture could not be used stands under it; the file dialog
  for a picture lists PNG, JPEG and GIF, and the one to import an
  identity JSON.
- **Logs of 24 channels.** As the web client (`LOGS_MAX`), a server's
  state keeps the messages of at most 24 channels: opening another lets
  go of the log of the one opened longest ago, and a message for a
  channel without a log is kept only while there is room; a channel
  opened again asks for its newest messages again. Before, every channel
  a message came in had a log, up to 2000 messages each and 256 MB in
  all. The 2000 messages a channel, and how reading far back lets the
  newest go and pages them in again, were already the web client's.
- **Where it differed:** a chip counts those who signed their reaction
  once that was checked, and a chip nobody signed goes, as on the web; an
  audit entry nobody signed says "not signed", in the web's words (still
  marked); a game's sounds are heard while deafened, as on the web.

- **Screens for a viewer who cannot show H.264: VP8.** A share starts in
  H.264 as before. When the server says that someone watching cannot show
  it (`screen_codecs`, servers with `codecs`), the program keeps what
  every such viewer of the call can show, read as the web client reads
  it, and goes on in the first of H.264 and VP8 in it: for everyone
  watching, from a whole picture, on the slots it has (the web client
  starts its share again, since a browser takes its codec from the
  server's offer; here each picture is sent with its own codec, and its
  time runs on). It stays in VP8 for the rest of the call, as on the web.
  A viewer who can show neither, or not what the others can, cannot be
  helped; the others keep their picture, and the sharer is told once a
  share (`native.share.noCodec`, in place of `noH264`). VP8 is held to
  what H.264 is: the same picture rate rules (`rate.rs`, the processor's
  too), the bit rate the connection gives, changed while it runs without
  a keyframe, keyframes first and when asked and at no other time. It is
  encoded by the processor only: the cards' encoders make H.264, so the
  setting for the card waits while a share is in VP8. The program now
  also offers VP8 when it joins, so a browser's screen in VP8 is shown as
  it comes (before, the server had the browser send it again in H.264);
  each screen's thread keeps a VP8 decoder beside the H.264 one, made
  with its first VP8 frame. VP8 cannot tell that a frame is missing, so
  the thread is told with each frame whether one was lost before it (by
  the packets, or dropped because it fell behind), and the VP8 decoder
  then waits for the keyframe that is asked for; without that, a screen
  shown by a debug build that fell behind came out in wrong colours until
  the next keyframe (found by `interop.sh`).
  The encoder and decoder are the crates `vp8-encoder` and `vp8-decoder`
  0.1.3 (Alakazam Labs; `(MIT OR Apache-2.0) AND BSD-3-Clause`, the BSD
  part from the reference decoder of RFC 6386), in Rust: nothing is
  built from C, nothing is needed on the system, Linux and Windows alike
  (`cargo clippy --target x86_64-pc-windows-gnu` is clean). Of libvpx,
  no crate builds it from bundled source as `openh264-sys2` builds
  OpenH264: `env-libvpx-sys`, `libvpx-native-sys`, `vpx-sys` and
  `media-codec-vpx-sys` link the system's, `shiguredo_libvpx` fetches it
  at build time, `hwcodec-libvpx-src` carries its source and builds
  nothing; the build of libvpx (its configuration, the generated CPU
  dispatch, nasm for its assembly) would have had to be written here. The
  lock gained these two entries and nothing else; they add no
  dependency of their own and build in seconds, and add about 230 kB to
  a stripped release program (the same probe with and without them:
  575,888 and 343,256 bytes). The encoder's output decodes to exactly
  the same pictures in libavcodec's VP8 decoder and in libvpx (ffmpeg,
  45 pictures of 720p), and the decoder matches the WebM project's test
  vectors as its makers say (not run here). Encoding takes, on one
  thread of this machine (an Intel Xeon at 2.3 GHz, four cores), from
  the pictures a share hands over, in a release build
  (`cargo test --release -p schatter-video --test speed -- --ignored
  --nocapture h264_and_vp8`, a desktop with scrolling text and a part of
  moving video, 300 pictures):

  | | H.264 (OpenH264) | VP8 |
  |---|---|---|
  | 720p at 30, 3 Mbit/s: a picture | 4.1 ms (slowest 18) | 17.1 ms (slowest 37) |
  | 1080p at 30, 6 Mbit/s: a picture | 9.8 ms (slowest 33) | 39.2 ms (slowest 81) |
  | what came out at 720p / 1080p | 0.23 / 0.73 Mbit/s | 3.0 / 6.0 Mbit/s |
  | decoded by a viewer (into the picture drawn), 720p / 1080p | 4.1 / 7.0 ms | 6.9 / 15 ms |

  So VP8 does 720p at 30 with room, and 1080p at about 25 pictures a
  second here: such a share is brought down by the processor's rule (a
  game held at two thirds of its size, text to fewer pictures), as any
  share the processor cannot keep up with. OpenH264 spends far fewer bits
  on this desktop than it was given; the VP8 encoder spends what it is
  given, up to its finest quantizer. For the encoder alone the release
  build leaves out overflow checks (28 ms at 720p with them): it reads
  only this machine's pictures and is safe Rust. What arrives stays
  hostile: a VP8 frame above 4 MiB, a keyframe that says it is wider or
  higher than 4096, an interframe before a keyframe are refused before
  the decoder sees them, a frame that does not decode asks for a
  keyframe, and the decoder runs inside `catch_unwind`; a damaged stream
  ends that screen's pictures until the next keyframe, never the program.
  Tried: `crates/video/tests/vp8.rs` (pictures and colours across, the
  keyframe rule over 300 pictures, rates changed while encoding, what the
  encoder refuses, a stream joined late, frames cut at every length,
  keyframes that lie about their size, a lost frame, 4000 rounds of random damage;
  200,000 rounds once, without a panic), the reading of what a viewer can
  show (unit test), the decoder threads fed both codecs, and in `e2e.sh`
  a share watched by a client of the core that takes VP8 alone, which
  decodes twenty pictures of it. Chromium's own VP8 (camera-like and,
  with the web client's content hint, its screen mode; 746 and 747
  frames, 320 × 180 to 1280 × 720) decodes here to exactly libvpx's
  pictures. In `interop.sh` (5c) a second Chromium,
  whose codec preferences leave H.264 out, watches the program's share
  beside the first: the program says it goes on in VP8, and both
  browsers play it (47 pictures each in three seconds, libvpx); the whole
  run passed, 25 of 25, with the browser's own VP8 screen (4c, 4d) shown
  in the colours a browser here shows it in. **Not done**: the
  notices of the libraries in the packages have gaps (`docs/ARCHITECTURE.md`
  → Known gaps 34). Not tried against Firefox, nor on Windows.
- **Films and sounds in the messages play as in the browser.** A film
  attached to a message plays in it, at the web client's size (as wide as
  it is, 420 points at most), with the browser's controls: play and
  pause, the time, a bar to seek on, the volume and turning the sound off;
  and large over the window (the button in its corner; Space pauses, ←
  and → go five seconds, M turns the sound off, Escape closes). A sound
  has the same controls under its tile. At its end a file stays, held
  there, and plays again from the start. What plays: H.264, VP8, VP9 and
  AV1 in MP4 (also in fragments, as phones and screen recorders write
  it), QuickTime (`.mov`, also turned upright where a phone was held so),
  Matroska and WebM, with AAC, MP3, Opus, Vorbis, FLAC or PCM, up to
  64 MiB as on the web; its sound follows the sound card's clock and the
  pictures follow the sound, and pictures that fall more than a second
  behind (a decoder slower than the film) go on from the last keyframe
  due. A sound plays in Ogg (Vorbis, Opus, FLAC), FLAC, WAV (PCM of 8 to
  32 bits, floats), MP3, AAC (ADTS, MP4, `.m4a`), Matroska and WebM, up to
  64 MiB as on the web and of any length to four hours, read as it plays
  rather than decoded whole first. A film in HEVC, or in AV1 of the
  professional profile (12 bits or 4:2:2), says so and stays a file to
  download (why: "What it does not do yet"); one whose sound has no
  decoder here (AC-3, E-AC-3, ALAC) plays without it and says so. It is read and decoded on one thread of its own, with every
  size, count and time in the file held to bounds before it is believed
  (`docs/ARCHITECTURE.md` → "The native client"). Two crates entered
  `Cargo.lock` for it: `fabric_vp9` 0.1.1 (MIT or Apache-2.0, safe Rust
  without dependencies, bit-exact with libvpx; after libvpx's decoder,
  whose BSD licence and patent grant come with it) for VP9, and
  `fabric_av1` 0.1.1 by the same makers (MIT or Apache-2.0, safe Rust
  without dependencies, no `unsafe` in it though it does not forbid it;
  after the AV1 specification and libaom's decoder, whose BSD licence and
  the Alliance for Open Media's patent licence come with it) for AV1 of
  the main and high profiles: 8 and 10 bits (made 8 to be shown), 4:2:0,
  grey and 4:4:4, film grain applied. It matched dav1d to the byte here on
  six streams of libaom, SVT-AV1 and rav1e (10 bits, 4:4:4, film grain,
  hidden frames among them). VP8 is the screens' `vp8-decoder`, the
  containers are read here, H.264 by OpenH264, sound by symphonia and
  libopus as before (Vorbis, FLAC and PCM were in symphonia's features
  already). VP9 is decoded on one thread without SIMD: some 7 ms a
  picture of 360p, 27 of 720p and 60 of 1080p here, so a film of 1080p
  at 30 a second falls behind its sound and, each time it is a second
  late, goes on from the last keyframe due. AV1 is slower still, on one
  thread without SIMD as well: some 10 ms a picture of 360p, 45 of 720p
  and 105 of 1080p here (VP9 took 9, 35 and 70 on the same pictures), so
  already a film of 720p at 30 a second falls behind and goes on from
  keyframe to keyframe; 360p plays whole.
- **The voice panel, the screens and the soundboard, as on the web.**
  While one is silenced (a moderator's mute, or a channel one may only
  listen in) the mute button shows the microphone off and does nothing,
  and the microphone is not taken, nor does a sound play; a sound that
  played stops. The Share button follows the channel's `share` right and
  says `sidebar.voice.noShare` where there is none, and waits for the
  call. A click on someone in a voice channel opens their card (their
  volume is in it), a right click their menu; a click on the
  channel one is in does nothing. The watch button is in the accent while
  a screen is watched, with the web's short tooltips. Voice that did not
  come stays in the panel as "Voice unavailable" with its reason until
  dismissed, and a call that ended on purpose (moved, kicked, a server that
  gave up) leaves a note a click puts away. Without a server the column
  says "Schatter". Screens: one button puts all watched screens on the full
  screen, the controls of a tile fade when the pointer has rested 2.5 s,
  a screen's mute icon follows deafen, and one's own share opens large and
  live (its picture in the panel, or Escape to close) and counts who
  watches it, names on hover. The soundboard's button and the pad of a
  sound that plays are lit, the board says why nothing can be played (join
  first, or silenced) and its pads wait, its volume goes down to nothing
  on its slider and reaches a sound that plays, a pad beyond what the
  role keeps says so, the add button goes where the places are taken, a
  sound that cannot be added says which of too many, too large, no sound
  or not kept, and a sound has any colour (a palette of 44, and a field for
  `#rrggbb`). A dialog that opens puts the board away. The
  words the voice code said in English (no microphone, could not join,
  could not share, a server that gave up) are the web client's. Where a
  viewer's connection cannot show what is sent, the share goes on in VP8
  (above); the viewer's tile says "Waiting for the screen" as the web
  client's does. A rest of the pointer on someone in a voice channel
  opens their card, as a press does. Tried: unit tests (the
  microphone and sounds while silenced, the volume, the notices' words, the
  codec rule, the palette), and in `e2e.sh` the right click on a person.
  Not tried against a real moderator's mute.
- **Connecting is the web client's.** A server that cannot be reached is
  tried again after 1, 2, 4 … 30 seconds (a quarter more or less, the web
  client's numbers), the state says "attempt n of 8" with a "Try now",
  and after the eighth it is given up on, as the web client does: it says
  so and offers "Try again". A server given up on for not being reached
  is tried again, with the count started over, when the network comes
  back (a route out that was gone is there again, looked at every two
  seconds: `online.rs`), as the web client does when the browser is online
  again; one that refused (kicked, banned, another key) is not. Someone who was kicked or banned is not
  connected again by itself, and the state says why in the server's own
  words. "Remove from list" is on every state but the online one. An
  invite the server did not take is called invalid. What goes wrong when
  connecting (the server's proof, its version, the address, the login)
  uses the web client's words in the person's language. While a server is
  not there the middle shows why, not its last channel, as on the web
  (the chat comes back with the connection).
- **A notice is seen wherever there is one**, also with no channel open
  (before: only under a channel). "Voice unavailable" and why, or why a
  call ended (a refused join, a moderator, the channel gone, a server
  that was given up on: "Voice ended: … is no longer connected"), stay in
  the sidebar until put away with Dismiss, instead of a notice that was
  gone after six seconds.
- **A server without `read`** keeps where each channel was read here
  (`read.json`, by the server's key; as the web client keeps it in the
  browser), so that its channels are not all unread after each start; one
  with `read` is told where reading starts for a channel it has no
  position for. A server taken off the list takes its marks with it.
- **Names are checked before they are sent**, with the web client's
  rule and words (`core.name.*`) and the server's limits (a person's,
  a channel's, the server's own, `server_name` is read from `ready` now),
  not a fixed 32 and 48: one's own at first and later, a channel's, a
  server's, a group's. A name that would be refused is said under the
  field and not sent.
- **An identity file that cannot be read** is put aside as it is
  (`identity.unreadable.<ms>.json` in the program's folder, never over
  another), a new identity is made and kept, and a dialog says so, as the
  web client does with its stored identity; where the file cannot be moved,
  it stays, the new identity is not kept and the dialog says that. A file
  chosen to import that is no identity says "This is not a Schatter
  identity file", and one whose secret does not read says it is damaged.
- Tried by unit tests (the schedule, the states, kicks, ban, the giving
  up and the call that goes with it, the words of each failure, invites,
  the marks, the names) and by steps in `tests/e2e.rs` against a real
  server (kicked in a call; a server that is not there, with the waits cut
  by `SCHATTER_RETRY_SCALE`; invites; an unreadable identity). The window's
  buttons ("Try now", "Remove from list", Dismiss) were not pressed by a
  test.
- **Channel permissions, the settings and the terms, as on the web.** A
  channel's permissions say "Server default: …" where the channel has no
  list of its own and the server's defaults have one (the dialog asks for
  the defaults' list as well, as the web client's does), and moving a
  channel up or down is one `channel_update`, one entry in the audit log.
  The voice gate's level goes the web's whole range, -70 to -10 dB, in steps
  of 1 dB. Shift, Ctrl, Alt or Super alone, either side, can be the
  key to talk, as the web's `e.code` allows (the desktop app's choice is
  taken over); so can Caps Lock where the system can be asked what it
  does: on X11 and on Windows, while the window is in front. A Wayland
  desktop tells a program nothing of that key, so there it cannot be the
  key, and Settings says so. The Screen page lists the programs whose sound
  a share carries, as the share menu does. Under 640 points the settings
  put their pages above what they hold, three to a row. A term's
  explanation opens by Tab and by a press (Return and Space too), stays
  until a press elsewhere, Escape or the keys moving on, stands above the
  term where there is no room below it, and the term is underlined in
  dashes (every other letter: Rune underlines in one line only). A game
  invitation that is refused says so in the window's language. **Not
  tried**: Caps Lock on a real X11 desktop or on Windows, and a modifier
  alone on Wayland and Windows (the unit tests and `look.rs` cover the
  rest).
- **The chat, as the web client has it, in the details.**
  - Two people of one name are told apart: the start of the key
    (`abcd·efgh`) stands beside the name in the messages, in an ephemeral
    message and in the list of members, where another person here bears
    the same name (case and the space between words do not count; the
    forms Unicode's NFKC folds, such as full-width letters, are not folded
    here, as there is no table for them).
  - "Jump to present" shows whenever the list is scrolled 64 points or
    more from its end, as well as after a jump that left newer messages
    unloaded, and also where one may only read.
  - A selection runs from one message into another and copies as the web
    client copies: one line a message, "Name (time): text", where more
    than one message or a whole one is taken; a part of one message is
    copied as it is. A message taken whole reads as it was written (a
    quote with its `> `, code as typed, a mention as `@Name`), a message
    of files alone as "📎 name" or "📎 3 files", and a message with
    nothing selected in it is left out (`ui/copy.rs`, which is the web
    client's `copy.ts` over what Rune says is selected).
  - `@everyone` and `@here` reach everyone only when picked from the list,
    and the list offers them as the web client decides (the channel's own
    `mention_everyone` where the server has access lists, else whoever
    moderates). The list follows the caret (a click, the arrows, Home,
    End). It is a list of options for the line, whose keys stay in the
    line: a press on an entry leaves them there, the entries are not
    reached by Tab (Tab takes the one that is lit), and the list closes
    when the line loses the keys, as the web's does.
  - An edit the server refuses comes back into the line with what was
    typed, and so does an ephemeral message that was refused before it
    went anywhere (with its files), never into an ordinary message.
  - The same file attached twice is dropped, with the web client's
    sentence, and does not fail the message; an empty file, and one
    larger than the server takes, are refused with a sentence and no chip.
    Turning ephemeral writing on or off stops and drops what was being
    uploaded. "Shown for" is a list to choose from. The composer has the
    thin dashed line while writing ephemerally.
  - A narrow window folds as the web client's does: up to 1040 points the
    members are a panel over the window, up to 760 the rail and the
    sidebar too, with a veil that closes it, Escape, a button in the
    header (`chat.nav.open`) and the choice of a channel closing it.
  - A sound attached to a message plays in the chat (see "What it does not do yet"); a file
    says "filed as {name}" where the server holds it under another name,
    "Checking…" while it is fetched to be saved, and why it could not be
    saved under its tile.
  - An animated GIF moves in the viewer and as a picture of an ephemeral
    message, bounded in frames and in memory (see "where they differ").
    One's own ephemeral pictures are shown from what was read to be sent.
  - Smaller: the topic can be selected and copied, the list is announced as
    a log, the day separators say the weekday, "2 h" and "3 d 4 h" are
    written as the web client writes them, the initials of a name are
    those of its first and last word, a quote of a message whose
    signature fails says so, a long line of code scrolls sideways, a
    spoiler is named "press to show".

- **Moving from the desktop app.** The first start takes over what the
  desktop app left on this machine: the identity, the servers with their
  keys, the settings that mean the same here, and one's picture, read
  from its folder and never written there. What cannot be read is said,
  with the way by hand (export there, import here). One's own sounds of
  the soundboard are taken too, from the desktop app's IndexedDB (a
  LevelDB of Chromium's own, read by `idb.rs` with the bounds of
  `leveldb.rs`: at most 64 of them, 5 MB each, one that does not read
  or does not decode is counted and said, the rest taken). Tried against
  folders Electron 44 wrote, a real IndexedDB of Chromium's for the
  sounds, and the same damaged at random; not against a desktop app a
  person used.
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
- **More of the web client's look** (`LOOK.md`): a person's card floats
  beside whoever it is of (from the members, a message, a mention, a
  voice channel's occupant, a screen and a poke), with their picture on a
  band, role, groups, what they do and Message, Poke or Edit profile; a
  right click on someone opens their menu (their card, key, connection,
  blocking, roles, groups, moderation). Someone's volume is in their card
  now, in a call with them. Invite and Notifications take dropdowns, and
  Notifications lists the voice channels written in; the groups a colour
  picker; the file browser the web's table, sorted either way, with a
  menu per file, files dropped on it, the lock of a private channel and
  the rule for deleting messages; the soundboard floats beside the voice
  panel with a slider and "+" tiles, and Escape or a press beside it puts
  it away. The Share button asks what is shared, as on the web, with what
  is shown, the pointer and the sound behind one entry (and a right
  click). "Show less motion" is taken over from the desktop app. Enter confirms a question and saves a channel, the
  server's name and a moderation; a channel sends only what changed; an
  invite link still good for these options is shown again.
- **Shares encoded by the graphics card** (Linux, VA-API; Intel and AMD),
  where Settings → Screen sharing asks for it; off unless switched on.
  The processor's encoder stays near 1080p at 60 pictures a second. libva
  is looked for when a share starts, not needed to start the program, and
  a share falls back to the processor when the card has no encoder or
  fails a picture. **Not tried on a graphics card**: it was written and
  tested on a machine without one, against libva's headers and a stand-in
  for libva. `README.md` says what to run on a machine that has one.
- **On Windows too**, through Media Foundation: the hardware encoder of
  H.264 the driver registers (Intel, AMD, Nvidia), asked for in the same
  setting, which Windows now shows. Its parameter sets are written again
  in this client's words and what it gives back is checked before it is
  sent; a driver that fails, misbehaves or stops answering ends in
  software, on a thread of its own so that the share goes on. **Not run
  on Windows at all**: built for Windows on Linux and run under Wine,
  which has no such encoder, and the rest tested on Linux against a
  stand-in. `docs/ARCHITECTURE.md` → Known gaps says what to try on a
  machine with each of the three cards.
- **The Windows build in use, under Wine** (`windows-use.sh`,
  `tests/wine.rs`): the program built for Windows, driven past its first
  screen as `e2e.sh` drives the Linux build. It found three faults,
  mended:
  - **No file dialog opened, on any system.** Rune's system dialogs are
    a feature this program never asked for, so the paperclip, saving a
    file, choosing a picture and exporting or importing the identity each
    got an error back that nothing showed. The feature is on now: Windows
    shows its own dialogs (rfd, the one crate added to `Cargo.lock`),
    Linux the desktop portal's.
  - **A file saved on Windows was offered the temporary folder**: the
    dialog started in `$HOME\Downloads`, and Windows has no `HOME`. It
    starts in the Downloads folder the shell knows now
    (`SHGetKnownFolderPath`), and the identity is exported from the
    person's own folder (`%USERPROFILE%`), not the temporary one.
  - **`windows.sh` ran nothing on a machine new to Wine**: it made its
    Wine directory with the mingw libraries in `WINEPATH`, whose 32-bit
    half then loaded mingw's 64-bit `zlib1.dll`, and every program after
    it failed with "could not load kernel32.dll". It makes a directory of
    its own, before those libraries are named; its window step set a
    variable the program does not read (now `SCHATTER_NATIVE_DIR`), and
    its installer took the 1.2 GB debug build (now stripped).
  Also: a server that cannot be reached says why with `--trace`
  (`TRACE unreached …`). Not tried: Linux's portal dialog on a real
  desktop (no portal under Xvfb, where it answers with an error as
  before).

- **Small things of the web client, closed.** The voice error stays under
  the microphone test; the dialogs for the server's settings, groups and
  moderation scroll under their head on a small window, and every dialog's
  panel is named by its title; numbers take the mark of the language from
  one table. A jump the server refuses returns to the present; the error
  of a reactions fetch is taken as the web takes it (quiet for a message
  that was deleted, a rest after "slow down"); a later `server` frame naming
  another id than the one proved ends the connection (in the core, tried in
  `core/tests/hostile.rs`); the first name entered tries again the servers
  that refused without one. "Viewing" is one thing, the web's (window in
  front and focused, this server and channel, no dialog), for counting, for
  reading and for notifying: nothing is notified while the window is in
  front. A notification takes the place of the one before with the same
  key, as the web's tag does (a message's id; the notification server's
  `replaces_id` on Linux, 50 remembered; the toast's tag and group on
  Windows, not run there). A reaction chip is dashed and faint until who
  reacted is checked; "Connecting to …" has the breathing mark (still under
  less motion); the viewer gives the keys back to the picture; a screen's
  sound has a slider (0 to 200 % in steps of 5); the server banner is as
  high as its picture is in its shape (at most 45 % of the window); the
  link in the invite dialog can be selected; a moderation's reason has the
  server's limit (`reason`, now in the core's `Limits`). Tab and Shift+Tab
  staying inside a dialog is tried in `tests/look.rs`. Not tried: the
  Windows toast's tag and group.
- **A channel of pictures comes in at once, and is held to what it
  shows.** A thumbnail is made the size of its box (400 × 300 points) at
  the window's density and zoom, not 800 pixels a side whatever the
  screen: at a scale of 1 a thumbnail of 960 pixels is kept in 360 kB,
  not 2.6 MB, and made again, sharp, when the window comes to draw at a
  greater density. Decoding a picture no longer holds its server's turn,
  and is optimised in debug builds too (from 260 to 22 ms for such a
  thumbnail). A server that says "too many" (its budget for downloads, 240
  at once and then twenty a second) is asked again a second later, where
  the picture was shown as not read for a minute. No more are asked for
  than a server's queue takes (one run asked 36,049 times for what did not
  fit). Where not all of a log's pictures fit, those of the newest rows
  stay and the oldest go, where it was the other way round. Past 400, the
  oldest rows' pictures stay blank, where they were fetched again in a
  circle with every message. `verify_memory.sh`, 320 thumbnails of 960
  pixels: all fetched in 4 seconds, where 117 to 131 came in 20; none again
  while messages come in (was 170); the program's own memory 8 → 211 MB at
  most (was 8 → 360 MB, the 256 MB the pictures may take full); 480
  thumbnails, 400 fetched once and none again (was 204 again in 30
  seconds, 1899 against a server with its limits).
- **Declared per-monitor DPI aware on Windows** (PerMonitorV2, else
  PerMonitor) in the program's manifest, where winit's call when its event
  loop is made said so only from then on.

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
  reactions to one's messages if wanted (on Windows as toasts, not run
  there yet). A click opens the channel. The window's title counts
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
  all, fills the screen (its button, or a double click; Escape goes back). Each shows who watches. A screen's sound has a volume
  and can be muted. H.264 in both directions.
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

## What it does not do yet

`INVENTORY.md` goes through the Electron client, every component of
`client/src` and every function of `desktop/*.js`, and says for each
thing whether this program does it, with the place in both. It was
made true again for the tree after the merges of the day, films and
the smaller items included, and since then channel permissions, settings,
terms, the cards, VP8, the cost of watching screens and the small items
of dialogs, errors, the desktop and looks, the last rows, four
differences closed after them, and the motion of cases and a film's
controls: 1146 lines, 1114 of them present, 1 partial (the sound of a share on Windows),
1 that differs on purpose (six screens watched at once), none absent or
in work, and 30 that only a browser needs. This list is its "What is
missing", shortened; where the two differ, the inventory has the
detail. What is missing, what a person would miss most first:

Whole parts:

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
2. **Windows itself**: the program, its capture (Windows.Graphics.Capture,
   DXGI, GDI), the screen's sound, toasts, the tray, the keys, the
   taskbar's flash and the updater are built and compile-checked for
   Windows, and the program, the installer and the update were used under
   Wine (`windows-use.sh`). On Windows itself only the tests have run
   (toasts, the tray, the identity, a second start); capture, the
   screen's sound, the keys, the installer and the update have not.

Nothing smaller is left in the inventory. A channel is held 2000
messages at a time, and the logs of 24 channels, as in the web client:
scrolling back past that lets the newest go and pages them in again on
the way down, in both.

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
  to say) and by `FlashWindowEx` on Windows (not run there), as the
  desktop app flashes its own; neither blinks its title, which only the
  browser's tab does.
- Packages: none for macOS (the desktop app has none either, and the
  program was never built there); x86_64 only; nothing is signed unless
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
  changes to its CPU painter and X11 frames (`../third_party/rune`,
  `RUNE-CHANGES.md`), and Rune takes no pull requests: what is
  wrong in it is reported there or worked around here. The window was
  rewritten from GPUI to it after 0.1.0; `e2e.sh` and `interop.sh` pass on
  it, on a virtual X display with Vulkan on the CPU, and nothing else was
  tried (see "Not tried" and the lines below).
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
  second test opens cases. The tray is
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
  it says so and skips. All of it passes again with the buffers read
  rather than mapped (below).
- `wayland-share.sh` on **Ubuntu 26.04's Sway 1.11, `xdg-desktop-portal`
  1.21.1, `xdg-desktop-portal-wlr` 0.8.1 (stock: it takes screen copies in
  memory, through `ext-image-copy-capture`), PipeWire 1.6.2 and
  WirePlumber**, in a chroot of that release (the programs built on Ubuntu
  24.04, against PipeWire 1.0.5's headers), no GPU. Before the change
  above the first share ended the probe with SIGSEGV (`memcpy` from the
  stream's buffer, mapped `---s`, in `process`), which is what the
  workflow's runner showed (the probe silent after "token given"). After
  it:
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
    (`tests/windows_shell.rs`), which until now ran only on Windows.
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
    the new start removes what was loaded.
  Seen and not explained: under the script each start of the Windows
  program takes some ten seconds before its `main` (which reaches its
  window in a hundredth of a second, measured), where a start outside it
  takes half a second; once in seven runs a start of the installed
  program said nothing past its identity for a minute and the update
  test failed. Neither came back when tried alone.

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
- **Windows itself.** Under Wine 9 the Windows build is used as a
  person uses it (`windows-use.sh`, under "How it was tried"): text,
  files both ways through the system's dialogs, settings, a call through
  WASAPI, its screen shared with GDI and another watched, a game, the
  tray, an update through the installer. The runs found five faults of
  the Windows build, all mended (two writes of one file at once refused,
  the game host unoptimised, no file dialog at all, a save offered the
  temporary folder, `windows.sh` itself). What Wine cannot show, and so
  still needs a real Windows:
  - **one copy per directory**: Wine 9 makes a second named pipe with
    `FILE_FLAG_FIRST_PIPE_INSTANCE` where Windows refuses it
    (`ERROR_ACCESS_DENIED`, as documented), so a second start under Wine
    runs beside the first; `packaging/wine/first-pipe.c` shows it, and
    the hand-over is skipped there only where it finds that;
  - **the window on the graphics card**: Wine has no DirectComposition
    (`DCompositionCreateDevice2` is not implemented), and Rune draws on
    the processor there;
  - **the tray without help**: Wine shows an icon only where an XEmbed
    tray runs (stalonetray in the script); Windows always has one;
  - **symbols beyond the program's fonts**: Wine's fonts have no "▸"
    (U+25B8, before "Guests"), which Windows' Segoe UI Symbol has; it is
    drawn as a box there;
  - **toasts**: Wine has no class for Windows' XML parser;
  - the screen's sound, Windows.Graphics.Capture and DXGI (below).
  None of the capture made since 0.1.0 has run on a
  real Windows: Windows.Graphics.Capture, DXGI desktop duplication, the
  pointer drawn from DXGI's shapes, several monitors in one picture, a
  capture made again after a display change, sleep or the lock screen,
  and the fall from one way to the next were checked by the compiler and
  by tests of their arithmetic on Linux only. Wine has neither way, and
  under it every share fell to GDI, as it should. The yellow border is asked away and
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
