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
  header (it replaced the games bar at the foot of the sidebar): pool at
  this window, inviting the channel, joining the newest invitation, the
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

- **The microphone's gate** is a sensitivity from 0 to 10 (the gate crate's),
  not the web's threshold in dB with a meter; the devices are a list to
  choose from rather than a select; and the keys that work in other
  programs are there. The quick gate controls that sat in the voice panel
  went: they ran over its edge, and Settings → Voice and Ctrl+G do the same.
- **Screen sharing** offers what is shown (screen, monitor, window), the
  pointer and the screen's sound, which a browser decides for itself; the
  bitrate is chosen from a row (the unit is in its label, so the row fits).
- **Unread dot** in the rail: to the left of a server here, at its top right
  on the web.
- **Language** is a segmented row instead of a select: there are three
  choices, all in view.
- **About** names the program and what it is, where the web shows a build.
- **Profile** says where the identity file is kept, to carry it by hand.
- **Adding a server** has a field for the invite of its own.
- **The rail's menu** on a right click exists only here.
- **Times** follow the system's clock (24 hours here), not the browser's.

## What still differs

- **Poke** is not in a member's card yet.
- **Words explained** have a solid line under them, where the web's is
  dotted: Rune underlines no other way.
- **Tooltips** are Rune's own, not the web's `.tip`.
- **The font** is Inter, which Rune brings, where the web takes the
  system's; code is in the system's monospace.
- **Things move**: Rune eases new rows of the chat in and fades what a
  hover reveals, where the old window and the web cut.
- **Small offsets**: the start of a channel ("This is where #general
  begins", "Today") stands about 9 px higher; the voice panel is 4 px
  taller; hints have about 1 px more between lines.
- **A game's table** is as large as the web's (72 % of the window's height
  less 96, or the tile's width).
- **Your own reaction** looks the same in both (a tint and an accent ring);
  in the pictures of `compare.sh` only Gus has reacted, so only the web's
  chip wears it.
- The emoji picker takes some seconds to appear the first time in a debug
  build on a software Vulkan driver (about 1900 glyphs are drawn).
