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
  line, not under it; 40 px rows. The card opens under the row, as wide as
  the column: name and short key, then "Connected for" and "Idle for" as a
  table, the rest behind "Details", and its actions in words.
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
  inside it, where no desktop looks) and sets `_NET_WM_ICON` for window
  managers of X11. On Windows the icon is in the program's resources
  (`packaging/windows/schatter.rc`), where the window and Explorer take it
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
  with the time it stays open; but the level is one of eleven, -70 to
  -30 dB in steps of 4 (the gate crate's sensitivity, 10 to 0, which also
  says how sure of a voice the gate has to be), and comes as -54 dB, not
  -45. After everything the web's page has come what only a program on
  a desktop has: the speakers to play on, the keys that work in other
  programs (the web shows those too, in its desktop app), and whether
  closing the window keeps the program in the tray. The quick gate controls that sat in the voice panel
  went: they ran over its edge, and Settings → Voice and Ctrl+G do the same.
- **Screen sharing**: what is shown (screen, monitor, window), the pointer
  and the screen's sound, which a browser asks or decides for itself when a
  share starts, are chosen with a right click on the Share button of the
  voice panel; Settings → Screen sharing is the web client's page.
- **Unread dot** in the rail: to the left of a server here, at its top right
  on the web.
- **Where the identity file is kept**, to carry it by hand, is said when
  "Export to a file" in Settings → Profile is pointed at.
- **The rail's menu** on a right click exists only here.
- **Menus on a right click** (or the Menu key, or Shift+F10), drawn as the
  rail's: a message's has Reply, Add reaction, Copy text, Edit and Delete
  as its toolbar allows, and a channel's row Mark as read (where it is
  unread), Copy name, Files, Settings and Delete where its row's buttons
  are, in the web client's words and order; a member's row opens their
  card as a left click does. Where the web leaves the browser's own menu
  (over a selection, a link or a picture), the message's menu has Copy and
  Select all, Open link and Copy link, or Open picture and Save picture
  first, above a line; the topic has Copy and Select all over a selection.
  A menu takes the keys as it opens (Up and Down move, Return picks) and
  gives them back to what opened it when Escape or an entry closes it.

## What still differs

- **Words explained** have a solid line under them, where the web's is
  dotted: Rune underlines no other way.
- **Tooltips** are Rune's own, not the web's `.tip`.
- **The font** is Inter, which Rune brings, where the web takes the
  system's; code is in the system's monospace.
- **Things move**: Rune eases new rows of the chat in and fades what a
  hover reveals, where the old window and the web cut.
- **Small offsets** of a pixel or two here and there.
- In the pictures of `compare.sh`, what cannot be the same: the names (Gus
  on the web, Mo here), their keys, the number in "Open the microphone
  above" (-45 there, -54 here), and the build in Settings → About.
- The emoji picker takes some seconds to appear the first time in a debug
  build on a software Vulkan driver (about 1900 glyphs are drawn).
