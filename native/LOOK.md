# How the native client looks next to the web client

The native client is meant to look like the web client. `./compare.sh`
puts both on one server with the same messages and photographs them scene
by scene, side by side (`compare.mjs` lists the scenes). This file says
what was brought into line, where the native client keeps its own way on
purpose, and what still differs.

## Brought into line with the web client

- **Sidebar**: the server's name is a button with the chevron shown only
  while pointed at or open; its menu opens below it, as wide as the column,
  in words without icons. Section heads are 32 px with 16 px between
  sections; rows are 36 px, hovered on the main surface; the voice channel
  one is in is marked like the open text channel. People in voice: 24 px
  pictures, 32 px rows, indented as on the web; their volume opens under
  their row.
- **Voice panel**: on the main surface, the status in the accent, the
  channel (and the server only when it is not the one in view), and five
  buttons spread over the width; leaving is no longer red.
- **Oneself**: a 48 px row with a margin and round corners, the settings
  icon shown while pointed at.
- **Messages**: 16 px between authors (a list row keeps no margin, so the
  space is now padding around the row); a mention has the 3 px accent bar;
  the hover toolbar is the web's `.toolbar` with 32 px buttons.
- **Rail, in both clients**: the server in view is a 40 px square with round
  corners in the accent (the native client had it first and it was
  preferred, so the web client took it over), the others round on the
  fill; the first stands in line with the server's name beside it.
- **Spoilers**: a box with round corners as tall as the letters, not a
  square one filling the line.
- **Words explained** (`Term.svelte`): a dotted line under them (dots of
  one pixel, one apart) and, while the words or the box are pointed at, the
  explanation in a box right below them, on the fill with its ring and
  shadow, over a dialog too: "key" and "Public key" (Profile), echo,
  noise and level, Deafen and the Super key (Voice), resolution, frame rate
  and bitrate (Screen sharing), the accent (Appearance).
- **Games**, in both clients, behind one Games button in the channel's
  header (it replaced the games bar at the foot of the sidebar): a row for
  each game, and under the one picked how many play, its players at
  this window and inviting the channel; joining the newest invitation, the
  game's sounds, closing it, and where tables are off, why, and switching
  them on for whoever may. The server's settings have "Tables for games"
  here too.
- **The stage**, in both clients: watched screens and a game stand in the
  same place, under the channel's header and above its messages, with the
  channel's margins; a game is a tile with round corners, its table as
  large as the stage allows (a game had taken the members' column before,
  in both). Here the stage was a strip above the header, edge to edge.
- **Composer**: says "Message #general", as the web does.
- **Channel header**: "#general" with the sign quiet and close, not an icon;
  the members button quiet, as on the web. Code blocks in 14 px with the
  web's 23 px lines.
- **Members**: "Online" without the count; the role at the end of the name's
  line, not under it; 40 px rows.
- **A person's card** (`PersonCard.svelte`, `UserCard.svelte`): 300 px,
  floating beside whoever it is of, to the right where there is room, else
  to the left, never past the window: their picture on a 96 px band, the
  disc riding its edge with a ring of the card's ground, name, short key,
  role and the colours of their groups, what they do ("In Lounge",
  speaking, sharing, idle) and Message and Poke, or Edit profile and the
  collection on one's own, and the button to the menu. A poke's line and,
  in a call with them, their volume as a slider, under it. It opens from
  the members, a message's author and picture, a mention, a voice
  channel's occupant, a screen on the stage and a poke.
- **The person menu**, on a right click on someone anywhere of those, or
  from the card's button: Show card, Copy identity key, Connection details
  (a well of facts), Block, the roles, the groups as check boxes, cases to
  give, and moderation; at the pointer, pushed in from the window's edge.
- **Invite** (416 px): the link with one button, Create before there is
  one and Copy after; "Expires" and "Can be used" as dropdowns side by side.
  A link made here for those options and still good for more than half its
  life is shown again (`madeInvite`).
- **Notifications** (416 px): dropdowns for the server and each channel,
  "# general" with its space, and the voice channels that are written in
  ("Voice channel Lounge").
- **Groups**: the colour of a new group in a box as a browser draws
  `<input type="color">`, opening a picker (a field of saturation and
  brightness, a bar of hues, the hex), beside the name and Create in one
  row; Enter creates.
- **Files**: the tree of channels in the server's order (a hash, a lock
  where a channel is private, a speaker for voice) with the folders of
  the open one under it, "/" first; the bar with where one is, Upload with
  its icon and New folder; a table of name, size, "Today"-style date and
  uploader, each head sorting, a second press reversing it; a menu per
  file (Download, Rename, Move to, Show in chat, Delete); files dropped on
  the list are uploaded into the folder open. Who may change a file is the
  rule for deleting messages, guests among each other included.
- **Soundboard**: a 360 px float beside the voice panel, its foot with
  the panel's: the name, the volume as a slider, Edit (in the accent while
  editing) and closing; "Mine" and "Server" with 44 px tiles, four to a
  row, and a "+" tile where one may add. Escape and a press beside it put
  it away.
- **Games menu**: each game's players at the end of its line; the one
  picked in a well, its name in the accent.
- **Share menu**: a click on Share asks "What do you share?" above the
  voice panel, as wide as it, and starts the share with the answer.
- **Appearance**: the eight quick picks in the colour each would have in
  the theme chosen, ringed when worn; with an accent of one's own a
  preview, and the colour and its strength as sliders over their
  spectrums; "Show less motion" after the faces. An accent is worn as the
  web wears it (`theme.js`): up to a strength of 0.3, the theme's
  lightness moved only where the colour could not be shown at it, and
  only as far as writing stays readable.
- **Cases** (`SkinBand.svelte`, `CaseOpening.svelte`): a gloss follows
  the pointer over a picture of the green tier and up, the foil of purple
  and gold drifts from 0 % 40 % to 100 % 60 % and back in nine seconds
  each way and follows the pointer while it is on the picture, and the
  sixteen stars of a gold item twinkle, each after its own delay, from
  0.15 to lit and back in 2.6 s; with less motion, or the window behind
  others, the foil rests at 30 % 50 % and the stars are lit, as the web's
  rest. The strip's mark jumps a quarter taller at each tile and settles
  in 90 ms, the crate squashes (1.04 × 0.94) and stretches (0.98 × 1.05)
  as it opens, and every tile of the strip shows its own picture.
- **A film's controls** (`<video controls>`): they fade in while the
  pointer moves over the film and out 2.5 s after it stopped or left,
  and stay while it is held; the menu behind the three dots offers the
  speeds Chromium's does (0.25 to 2, "Normal" ticked), the sound at its
  pitch; the large view is the screen, Escape a window again; Space, the
  arrows, M and F do what they do in a browser's player. In a message
  under 400 points wide the volume is its button alone.
- **The emoji picker** keeps the message it is for lit while it is open.
- **The line above the composer** ("Replying to …") is as high as the
  web's: its check box no longer makes it taller.
- **Dialogs**: Enter confirms a question, saves a channel, the server's
  name and a moderation, and creates a group, as the web's forms do.
- **Pictures of people**: speaking is a ring two pixels outside the
  picture; someone away is at 45 %.
- **Icon buttons** are quiet (`--text-3`) and brighten when pointed at.
- **Dialogs**: 14 px corners, the close button 16 px from the edge, the web's
  widths (416, 520, 720, 920) and at most 720 px tall.
- **Settings**: the pages on one segmented ground, 168 px wide, the open page
  on the surface, the dialog as tall as the web's (it no longer runs out of
  it). Profile: the name's Save only once it changed, the picture beside its
  button, Identity with its heading and the key as `abcd·ef01`. Messages:
  the web's two sections, "Notifications" and "Photos", with their hint.
  Appearance: the web's small pictures of each theme (rail, side, a line of
  writing, the accent), names below, the chosen one ringed. Check boxes:
  16 px, and their sentence wraps instead of running out of the page.
- **Emoji picker**: a float at the foot of the window on the right, without
  a veil or a title, eight to a row, as on the web.
- **App icon**: the mark (`desktop/icons/app.png`). The window has an app id
  (`schatter-native`, also its `WM_CLASS`), so a desktop matches it to its
  entry; on Linux the program writes that entry and the icon under
  `~/.local/share` (as the desktop app does; an AppImage's own entry is
  inside it, where no desktop looks; a deb, an rpm or the tarball in a
  prefix bring theirs, and then it writes none) and sets `_NET_WM_ICON` for window
  managers of X11. On Windows the icon is in the program's resources
  (`build.rs`, `packaging/windows/schatter.ico`), where the window and Explorer take it
  from.

## Where the native client keeps its own way

These were looked at and kept, because here the native client does better
or does something the web client cannot:

- **Glass, Clear glass and Liquid metal**, three themes the web client
  does not have (Settings → Appearance, after the web's eight). They change what
  surfaces are made of, never a size or a place, so everything above holds
  in them too. `LOOK_THEME=glass ./e2e.sh shots` photographs the window in
  one of them.
  - *Glass*: five lights under the window (sea green, violet, rose, blue,
    a little amber), the columns as panes of smoke with a hairline of
    light where two meet, the middle darker so that it reads; menus,
    cards, a message's toolbar and dialogs blur what is under them, and
    under a dialog the whole window goes out of focus. Nothing in it
    moves by itself.
  - *Clear glass*: the same under lights of a morning (sky blue, peach,
    mint, lilac, a small sun) and panes hardly smoked. What floats is a
    lens: it blurs what is under it only a little, bends it along its
    edge and has light on its rim (the lens is drawn once the float has
    come in; while it fades in it is a pane). From the next start
    after the theme was chosen, the lights are left out and what is
    behind the window shows through all of it: blurred where the desktop
    can do that (Windows 11; Wayland with a blur protocol), as it is and
    under more smoke elsewhere (seen in Sway). The settings say so while
    it does not.
  - *Liquid metal*: dark steel with a silver accent. The rail is a slab
    of metal that flows slowly; a rim of chrome runs round dialogs, menus
    and cards, round the server in view and round the button that goes on
    (which is told by its rim, not by a fill). The metal flows only while
    the window is in front, and stands still where the system asks for
    less motion.

- **The microphone's gate** is set as on the web, on the meter in dB and
  with the time it stays open, and the level in steps of 1 dB from -70
  to -10 (how sure of a voice the gate has to be goes with it from -30
  down), but it comes as -54 dB, not -45. After everything the web's page has come what only a program on
  a desktop has: the speakers to play on, the keys that work in other
  programs (the web shows those too, in its desktop app), and whether
  closing the window keeps the program in the tray. The quick gate controls that sat in the voice panel
  went: they ran over its edge, and Settings → Voice and Ctrl+G do the same.
- **Appearance**: the web's quick picks, preview and two sliders (colour
  0 to 359, strength 0 to 0.3 in steps of 0.005) for an accent of one's
  own, each painted as the theme worn would wear it. The sliders are this
  program's (a track and a round thumb), under the same strips of colour.
  Glass, Clear glass and Liquid metal take an accent by the same rule,
  measured against their solid colours.
- **Messages**: "Blink the taskbar icon" keeps the web's heading and
  switches; its hint says that here the window's title blinks.
- **About**: the web's lines and the patch notes, folded but for the
  newest. The first is marked "This version" with the accent's bar at
  its left, as in a browser, since the notes are the ones the program was
  built with; its ground stays the others'. The notes are plain text: bold
  and code are not set off.
- **What has the keys** is ringed as on the web (2 px of the accent, 2 px
  off). An entry of a menu and an emoji are told by their ground instead,
  as under the pointer. A click on a row of a list (a channel, a member, a
  server) leaves the keys where they were, where a browser gives them to
  the row.
- **Screen sharing**: what is shown (screen, monitor, window), the
  pointer and the screen's sound, which a browser asks or decides for
  itself when a share starts, are under "Screen, pointer and sound" at the
  foot of the web's share menu, and on a right click on the Share button,
  also while a share runs; Settings → Screen sharing is the web client's
  page. On Linux that part ends, while the sound is on, with the web
  client's "With sound from": "Every program", and without it the
  programs that play sound now, one to tick each (and those ticked
  earlier that are quiet, "not playing now"). The web's desktop app shows
  that list in its share menu and in Settings → Screen sharing; here it
  stands in the share menu only. A name is cut after 32 characters.
- **Show less motion** also stills what only this program moves: Liquid
  metal, the stage's fire, a case rolling.
- **Unread dot** in the rail: to the left of a server here, at its top right
  on the web.
- **Where the identity file is kept**, to carry it by hand, is said when
  "Export to a file" in Settings → Profile is pointed at.
- **The rail's menu** on a right click exists only here.

## What still differs

- **Words explained** have a solid line under them, where the web's is
  dotted: Rune underlines no other way.
- **Tooltips** are Rune's own, not the web's `.tip`.
- **The font** is Inter, which Rune brings, where the web takes the
  system's; code is in the system's monospace.
- **Things move**: Rune eases new rows of the chat in and fades what a
  hover reveals, where the old window and the web cut.
- **A person's card** goes to the right of its person, else to the left
  (Rune flips it no further: the web also tries below and above); its
  arrow is drawn where Rune put it. Opened from the menu ("Show card"),
  it stands beside the element the menu was opened on, as the web's does;
  a mention inside a message has none, and its card stands where the menu
  was opened.
- **What moves over a picture out of a case** is laid over it, where the
  web blends it: the gloss is white up to 0.3 at its middle (the web's
  0.55 as `overlay`, which lightens about half as much), the foil the
  same colours at 0.13, 0.07 on gold (the web burns them in as
  `color-dodge` at 0.2 and 0.1, which leaves the dark parts dark); Rune
  blends no other way. A picture among many (the shelf, the strip) has
  the web's own foil at rest, drawn into it by resvg. The drift and the
  stars are set ten times a second, where a browser moves them every
  frame; the gloss follows every movement of the pointer.
- **The strip's mark** jumps past the strip's edges here; the web clips
  its own jump at them (`.view` hides what overflows), so there it hardly
  shows. The crate is made lower by its scale and wider by the room
  between its letters, where the web scales it unevenly.
- **The tiles that fly past** are drawn from a picture a quarter of
  their size each way until the strip slows; the last ten and what
  follows are sharp. Nobody sees the difference at that speed, and resvg
  makes the smaller sixteen times faster.
- **A film's controls**, hidden, still take a press where they were (a
  browser's take it for the film); their menu has the speeds alone, no
  picture-in-picture and no download. At most three files play at once.
- **The colour picker** is drawn here; the web's is the browser's own
  (Chromium's has a dropper and fields for each channel).
- **Files**: renaming, a new folder and moving are asked in the file
  browser, over its list; the web opens a dialog of their own.
- **Small offsets** of a pixel or two here and there.
- In the pictures of `compare.sh`, what cannot be the same: the names (Gus
  on the web, Mo here), their keys, the language (set to English here, the
  system's there), the number in "Open the microphone
  above" (-45 there, -54 here), and the build in Settings → About.
- The emoji picker takes some seconds to appear the first time in a debug
  build on a software Vulkan driver (about 1900 glyphs are drawn).
