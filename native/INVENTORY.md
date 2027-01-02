# What the Electron client can do, and whether the native client can

The native client is to take the place of the Electron client (`desktop/`
around the Svelte client in `client/`). This is the list of what the
Electron client can do, each line looked up in `native/src` and `core/src`:
`client/src` component by component, `desktop/*.js` function by function.
Nothing here is taken from `RELEASE.md` or a README; every line was read
in the code, and none of it was tried by hand. The first
version was made on `6658e51`; it was made true again for the tree after
the merges of the day (`bb9ddb3`): every row that was not present was
looked up again, and a tenth of the present rows besides (taskbar
attention, the patch notes, reaction notifications, channel permission
lists, the soundboard, the person card and its menu, name checks, read
marks, the invite dialog, among others). Line numbers are those of that
tree; rows that were not touched may be a few lines off.

The words in the tables:

- **present**: the native client does the same.
- **partial**: it does part of it; the line says what is missing.
- **absent**: it does not.
- **differs**: it does it otherwise on purpose; the line says why.
- **in work**: another change under way builds it; the line says what the
  tree holds now. None is left: films in messages, the ten smaller
  items that were in work when this was counted (from the soundboard
  sounds of the desktop app to copying over several messages) and the
  cost of watching a screen are built and merged.
- **n/a**: something only a browser in a window needs.
- **S**, **M**, **L**: how large the missing part is. S is under about
  fifty lines and certain.

## Summary

1221 lines in all: 1187 present, 2 partial, none absent, none that differs on purpose, none in work, 32 that only a browser needs. A line is one thing a person can see or do, or one frame of the protocol; some things stand in two tables (a request and the button that sends it), so the numbers say how much, not exactly how many. The partial lines are the sound of a share on Windows, written and never run there, and who sees a new channel, of which one choice of four waits for its settings. (Before encrypted channels: 1197 lines, 1163 present, 2 partial. Before several sizes of a picture, the keyring and the encrypted conversations: 1167 lines, 1134 present. Before cameras: 1153 lines, 1120 present, 1 that differed. Before guest mode and the list of all channels' files, seven lines more: 1114 present, 1 partial. Before the motion of cases and the film's controls, three lines more, and the four differences closed with it: 1110 present, 31 only for a browser. Before the last rows: 1104 present, 7 partial, 1 absent. Before the small items of dialogs, errors, the desktop and looks: 1081 present, 30 partial. Before the cost of watching screens was cut down: 1080 present, 29 partial, 2 in work. Before VP8, counted the same way as now: 1078 present, 31 partial, 1 absent. Before the cards: 1067 present, 35 partial, 8 absent. Before the channel permissions, the settings and the terms were closed, as counted then: 1054 present, 45 partial, 8 absent. Before films and the ten smaller items were merged: 1027 present, 44 partial, 30 in work. This morning: 1136 lines, 726 present, 156 partial, 68 absent, 152 in work.)

| | present | partial | absent | differs | in work | n/a | lines |
|---|---|---|---|---|---|---|---|
| The Electron shell | 30 | 1 | 0 | 0 | 0 | 7 | 38 |
| The app and the protocol | 288 | 0 | 0 | 0 | 0 | 16 | 304 |
| The chat | 221 | 0 | 0 | 0 | 0 | 0 | 221 |
| Sidebar, voice, screens, cameras, soundboard | 209 | 0 | 0 | 0 | 0 | 5 | 214 |
| People, files, games | 239 | 0 | 0 | 0 | 0 | 0 | 239 |
| Settings and dialogs | 200 | 1 | 0 | 0 | 0 | 4 | 205 |
| **In all** | **1187** | **2** | **0** | **0** | **0** | **32** | **1221** |

How it was counted: the first word of the status cell of every table row (`in work (…)` counts as in work), by a script over the tables after the merge of the cards, the channel permissions, the settings, VP8, the cost of watching screens, the small items, the last rows, the four differences closed after them (the archive of conversations a browser kept, counted until then as nothing the native client needs, is taken over now) and the motion of cases and films. Not counted: the rows that only head a group of the app's table, and four rows with no one status (the spoiler row, the helpers of `util.ts`, and two that neither client has). A few rows were added where the web client had something the tables lacked; the counts include them.

Where the native client does more than the web client (the rows that say
"beyond the web", "native only" or "differs"), the web client has since
taken most of it over: the window keys (in a browser, the keys it keeps
for itself have an Alt+Shift stand-in or none), the choice of speakers
and the chosen microphone coming back, files attached waiting in their
channel, menus on a right click (messages, channels, a server in the
rail), the emoji picker beside its button, a reply starting a group, the
reply quote's " · ", the key in sixteen signs on the card, the
soundboard's question before Delete, its "Plays to everyone in…" and its
dark writing on pale pads, identity files held back and asked about, and
the card picture's stand-in said. Left with the native client: several
identities, the share menu's summary (a browser asks itself), the Glass
and Liquid metal themes, and what only a program on the desktop can do.

Nothing was found that a merge lost: where two sessions had built the same
feature, the one that is in the tree is whole and wired (taskbar attention
for join, leave, stream, poke and direct message, on X11, Wayland and
Windows; the patch notes in About; the notification for reactions and its
bell entry; the eight permission lists of a channel; the soundboard with
its lit pads and its name checks; the person card and its menu; name
checks in the welcome field, the settings, channels, servers and groups;
read marks; the invite dialog). One thing stands on code that no test or
tool here could run: the arrow keys between the settings' tabs rest on
Rune's `focus_group` (Tab kept inside a dialog on its `.modal` is tried
now, in `tests/look.rs`). The Windows toasts, tray and installer have run
on GitHub's Windows runner and under Wine, the updater whole only under
Wine; nobody has used any of them on a Windows desktop.

### Built with this inventory

Small things that were absent or wrong and are there now, each a few
lines. First what the inventory itself made (this morning), then what was
added when it was made true again.

- A person's being here is told to the servers that show it (`active`), on
  a key or a click, twice a minute at most. Before, others never saw a
  native client's person as active.
- A channel seen for the first time does not count its whole past as
  unread, and the server is told where reading starts (servers with
  `read`).
- Mute and deafen go by the web client's rules: deafening mutes, hearing
  again gives back what was, unmuting while deafened undeafens. Each has
  its tone.
- An invite link is made by "Create link" only. Before, opening the
  dialog and every change of its options made a standing invite and a
  line in the audit log.
- The permissions of a voice channel can be opened (its settings button
  was missing).
- A server that cannot be reached no longer shows `{tries}` and
  `{limit}` as written.
- Deleting someone else's message no longer shows `{name}` as written.
- Replying while editing lets go of the edit; before, the edited text
  stayed in the line and would have been sent as a new message.
- Where one may only read, or is timed out, notices and "Jump to present"
  are shown.
- A covered file that is no picture can be uncovered.
- A notification for a message of files alone names them.
- The line to write in says "Ephemeral message to …" in that mode.
- "Copied" is what a code block's Copy, the identity key's Copy and the
  person menu's "Copy identity key" then say, as their own words; the
  whole key is a tooltip on the short one in a person's card; an emoji
  says its name on hover; the time of a row says its day on hover.
- Escape puts the soundboard away; a file that is no sound is said to be
  none, not "too large".
- Timing out, kicking or banning has a Cancel button; deleting a text channel asks with
  its `#`; a server from before moderators lets whoever manages it
  invite.
- A game's invitation is written in the sender's language, and "not
  connected" in the window's.

Closed since (channel permissions, settings, terms; each with a test):

- A channel's permissions say "Server default: …" where the channel has no
  list and the defaults have one (the dialog asks for the defaults' list
  too, as the web client's does), and moving a channel is one
  `channel_update` with one audit entry.
- The voice gate's level goes the web client's whole range, −70 to −10 dB,
  in steps of 1 dB; Shift, Ctrl, Alt and Super alone, and Caps Lock where the
  system can be asked (X11, Windows), can be the key to talk; the Screen
  page lists the programs whose sound a share carries; under 640 points the
  settings put their pages above what they hold, three to a row.
- A term's explanation opens by Tab and by a press (Return and Space too),
  closes with Escape, and stands above the term where there is no room
  below; the term is underlined in dashes.
- A refused game invitation is said in the window's language.

Added when it was made true again:

- The count of mentions is not raised by a message that is unsigned or
  whose author is blocked (as the web client counts); the notification
  and the bell list already held to it.
- Invite and claim codes of a link are percent-decoded (`%2F` is `/`);
  a broken escape stays as written.
- `reply`, `mention` and `files` count as offered only with `msg2`, as in
  the web client.
- Removing a server also removes the version that was noticed for it;
  importing another identity lets go of the old one's picture, which was
  sent under the new key before.
- A refused invite link says why in the dialog, under the link; a
  `rate_limited` that names no request ends the wait for older messages.
- The hint under the tones in the voice settings; the settings open on the
  page left last (until the program ends); the whole key is the tooltip on
  the short one in the profile.
- "Only these" in a channel's permissions is disabled while nobody is
  chosen and sends nothing then.
- A file put into a folder from the file browser is refused up front when
  it is empty or larger than the server takes, as in the composer.
- A card or a person's menu closes when its server drops or is removed.
- The author of an ephemeral message opens the person's card on a press and
  their menu on a right click; so does a direct message's row and an
  entry of the bell (the menu); a group's colour on a member's row names
  the group on hover; a person in a voice channel is reached with Tab and
  opened with Return.

### What is missing, by how much it would be missed

(Closed since: a card's place, below or above where neither side has
room, and `aria-haspopup` on a member's row. Nine screens and cameras watched
at once are what a server passes on to one person.)

Not counting what is in work (listed after), most missed first. The tables
below have each of these with where it is in both clients. S is under about
fifty lines and certain; the ones that are S and not built here are still
open because they touch what other sessions are changing, or need a look
at Rune.

1. **The desktop.** A share's sound on Windows was written and never run
   there. The Windows toasts (now with a tag and group, so that one
   replaces another), the tray and the installer ran on GitHub's Windows
   runner on 8 and 9 December 2026, the updater whole only under Wine;
   none of them has a person seen on a Windows desktop. S and M.
2. **Films of one more format.** A film plays when its pictures are
   H.264, VP8, VP9 or AV1 (in MP4, in fragments or not, QuickTime,
   Matroska or WebM); HEVC and AV1 of the professional profile are a
   download (why: RELEASE.md), AV1 of 720p and above falls behind its
   sound and goes from keyframe to keyframe (one thread, no SIMD), a
   film's sound in AC-3, E-AC-3 or ALAC is left out, and three files
   play at once where the browser plays any number (each holds up to some
   590 MB at worst: RELEASE.md). HEVC as the browser plays it needs the
   graphics card's decoder. (Vorbis, FLAC and PCM in films and in the chat, and a
   sound of the chat up to 64 MiB as on the web, are built.)

### In work, and what the tree holds now

Nothing is in work now. Built and merged since this was counted, and
present in the tables now: the cost of watching a screen (a picture made
at the size it is drawn; the limit of watched screens stays),
films in messages (`film/`, `ui/film.rs`: H.264, VP8, VP9 and AV1 in
MP4, in fragments or not, QuickTime, Matroska and WebM, sound in AAC,
MP3, Opus, Vorbis, FLAC and PCM; HEVC is a download), a sound of the
chat up to 64 MiB, read as it plays (Ogg, FLAC, WAV, MP3, ADTS, MP4,
Matroska and WebM), the soundboard sounds of the desktop app (`idb.rs`), old
servers administered (`act_unsigned` in the core), being active while
speaking, why a game ended and why an invitation was refused, both in the
window's language, the pointer hidden on a full
screen, a refused global key not kept, trying again when the network
returns (`online.rs`), the version in About, read marks of voice chats,
the mention list keeping the keys in the line, copying over several
messages (`ui/copy.rs`), and screens in VP8 for a viewer who cannot show
H.264 (`crates/video/src/vp8.rs`, `screen_codecs` in `net.rs`; a screen a
browser sends in VP8 is shown, where the server had it sent again in
H.264 before).

Built since, from the lists above (small dialogs, errors and states, the
notification that replaces one, looks): the voice error under the
microphone test; dialogs that scroll under their head and a panel named by
its title; "not an identity file" and an unreadable identity file put aside
(`identity.unreadable.<ms>.json`) with a new one made; the language's
decimal mark in one place; a refused jump back to the present; the error
of a reactions fetch as the web takes it; a later `server` frame of another
id ending the connection (in the core); the first name entered trying again
the servers that refused without one; "viewing" as the web defines it for
counting, reading and notifying; Tab kept in a dialog, tried; a
notification that replaces the one before with the same tag; chips dashed
until checked; the breathing mark; the focus back to the picture; a slider
for a screen's sound; the banner's height; the invite link selectable; the
reason at the server's limit (`reason` in the core's `Limits`).


## The Electron shell (`desktop/main.js`, `preload.js`, `update.js`)

Function by function. "n/a" is what only a browser in a window needs.

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Does not start with remote debugging | desktop/main.js:18-22 | — | n/a | no browser inside | |
| `--auto`, `--probe-lock`, `SCHATTER_CLIENT` in development only | desktop/main.js:15-27 | — | n/a | native's test switches are environment variables (`native/README.md`) | |
| Writes its own desktop entry and icon at start (Linux), so that the desktop finds it | desktop/main.js:28-60 | native/src/icon.rs:42 (`install`), main.rs:213 | present |  |  |
| Window icon | desktop/main.js:669 | native/src/icon.rs:146 (`set`), main.rs:266 | present |  |  |
| Video encoded on the graphics card (VA-API), a switch kept in `encoding.json`, in effect from the next start (`gpuEncoding`, `setGpuEncoding`) | desktop/main.js:62-80, 549-560; preload.js:23-24 | native/src/ui/settings.rs:1453 (`gpu_setting`), store.rs:152 (`screen_gpu`), ui.rs:2816, crates/video/src/vaapi.rs, mf.rs (Media Foundation) | present | off at first; the Windows encoder has never run on real hardware |  |
| A share's sound on Linux: a sink of its own that the other programs are linked into (`shareAudio`) | desktop/main.js:82-195 | native/crates/share/src/sound_linux.rs (`ShareSound::start`) | present |  |  |
| What an earlier, crashed run left of that sink is taken away; and at quit | desktop/main.js:158, 604-610 | native/crates/share/src/sound_linux.rs (`Drop`, `unload`) | present |  |  |
| The programs that play sound, to pick from (`shareSources`, `sharePick`, at most 64 names of 80) | desktop/main.js:98-112, 591-603 | native/crates/share/src/sound_linux.rs (`sweep`; 32 names of 80), ui/dialogs.rs:1347 (share menu), ui.rs:2825 (`playing`) | present |  |  |
| A share's sound on Windows: the system's loopback without the app's own sound | desktop/main.js:531-535 | native/crates/share/src/sound_windows.rs, process_loopback.rs (WASAPI process loopback without own sound), tests/loopback.rs | partial | written, never run on a real Windows (`docs/ARCHITECTURE.md` Known gaps) |  |
| The page's own origin, CSP, the bridge held to the page's frame (`isOurs`, `fromApp`, `ipc`) | desktop/main.js:197-232, 506-518 | — | n/a | no page | |
| Permissions: microphone, screen, notifications, full screen, clipboard; the camera for one request after a press (`allowCamera`) | desktop/main.js (`permitCamera`), preload.js | — | n/a | native opens what it uses, the camera only for the person's press (net/camera.rs) | |
| A notification replaces the one before with the same tag; 50 kept for their click | desktop/main.js:241-248, 613-633 | native/src/desktop.rs (`notify`, `Replaceable`, `show`; 32 kept for their click), desktop/windows.rs (`show`, `toast_tag`) | present | the key is the web's tag (a message's id, `{id} {user} {emoji}` for a reaction, a poke's id, an ephemeral message's id), cut at 100; on Linux it is sent as `replaces_id` and 50 are remembered by key (`REPLACEABLE`), on Windows it is the toast's tag (16 hex digits of a hash, as Windows holds 64 characters of one) and group `schatter`; the Windows half was not run | |
| Notification shown with title (200) and body (500), strings only | desktop/main.js:612-633 | native/src/desktop.rs:62-70 (`notify`), toast.rs (`bounded`: 200, 400), desktop.rs:116 (`escape`) | present | Linux only; see next row |  |
| Notifications on Windows | desktop/main.js:626 (Electron's `Notification`) | native/src/desktop/windows.rs:70-150 (`register`, `post`: toasts under an AppUserModelID), desktop.rs:166 | present | Handed to the notification service and taken on GitHub's Windows runner; not seen on a desktop (Known gaps) |  |
| A click on a notification shows the window and opens the server and channel | desktop/main.js:620-624; preload.js:33 | native/src/desktop.rs:124-158, desktop/windows.rs:57, ui.rs:1373 (`Ask::Open`) | present | Linux |  |
| One instance: a second start shows the window of the first | desktop/main.js:250-262, 485-490 | native/src/main.rs:158-170 (`rune::single_instance`), store.rs:510 (`instance_id`), ui.rs:3934 (a second start shows the window) | present |  |  |
| The tray's words in the person's language (`setWords`, `takeWords`) | desktop/main.js:264-296, 456-460 | native/src/ui.rs:3304 (`tray_words`), desktop.rs:211 (`Words`) | present |  |  |
| Updates itself on the person's word: loads the package, checks size and SHA-256, replaces the AppImage or runs the installer, starts again (`canUpdate`, `loadUpdate`, `installUpdate`, `sweepUpdate`; `update.js`: `newer`, `offerOk`, `intact`, `download`, `placeAppImage`); progress shown | desktop/main.js:298-371, 541-547; update.js; preload.js:25-30 | native/src/update.rs:173 (`load`), 213 (`download`), 282 (`intact`), 128 (`place`), 359 (`put_in_place`), ui.rs:4261 (`offer_view`), 4411 | present | the Windows half ran whole under Wine; on GitHub's Windows runner the installer over a running program |  |
| What to share: a menu of the screens, then the windows; under Wayland the desktop's own dialog | desktop/main.js:381-392, 523-539 | native/src/ui/dialogs.rs:1347 (`share_menu`), crates/video/src/capture.rs:49 (`targets`); portal under Wayland | present | native adds monitors, the pointer and the kind of content to the same menu |  |
| Tray icon for each state (not in voice, in voice, muted, deafened) with a dot for unread mentions; tooltip "Schatter: {state}" | desktop/main.js:398-418, 448-466 | native/src/desktop.rs:225-300 (Linux, StatusNotifierItem), 367 (`icon_rgba`), 348 (`tooltip`); desktop/windows.rs:153-200 (Windows, `rune::Tray`) | present | on Windows its icon and menu ran on GitHub's runner and under Wine |  |
| Tray menu: Show, Mute, Deafen, Leave voice, Quit | desktop/main.js:419-432 | native/src/desktop.rs:328 (`menu`), desktop/windows.rs | present | Linux; Mute, Deafen and Leave are greyed outside a call, which the Electron menu does not do |  |
| A click on the tray icon hides the window when it is shown, and shows it otherwise | desktop/main.js:433 | native/src/desktop.rs:264 (`Ask::Toggle`), desktop/windows.rs:167, ui.rs:1364 | present |  |  |
| Closing the window keeps the app in the tray, always | desktop/main.js:468-476 | native/src/ui.rs:3944 (`close_asked`: hides), store.rs:167 (`tray`, true at first; needs a tray) | present | a setting can turn it off (Electron: always) |  |
| The first close says "Schatter keeps running in the tray. Quit from the tray menu." | desktop/main.js:470-476 | native/src/ui.rs:3947-3950 (`told_tray`, `core.desktop.tray`, as a notification) | present |  |  |
| Memory let go of after 30 s out of sight and not in voice (`trim`) | desktop/main.js:394-396, 436-447; preload.js:8 | native/src/ui.rs, fetch.rs (400 pictures, 256 MB at most, always) | n/a | | |
| Ctrl+Q quits | desktop/main.js:481 | native/src/ui.rs:4052 (`('q', false)`) | present |  |  |
| Ctrl + and Ctrl - zoom the window, Ctrl+0 sets it back | desktop/main.js:482-484 | native/src/ui.rs:4053-4057 (`zoom_by` 3925), store.rs:185-191 (`zoom_factor`, `zoom_step`), ui.rs:3605 | present |  |  |
| No application menu in the packaged app | desktop/main.js:494 | — | n/a | | |
| No spell check, so that no dictionary is fetched | desktop/main.js:496-502, 676 | — | present | native has none either | |
| The app's version told to the page | desktop/main.js:540; preload.js:11 | native/src/ui/settings.rs:1919 (About), main.rs:85 (`--version`) | present | the program is the app: its version stands in About and `--version`; One line names this program's version and build and the release of the desktop app whose changes it has (`version_line`); About also shows the folder of the identity and settings, with Open folder, and an update's SHA-256 as text to select |  |
| Keys that mute and deafen from other programs; the old key is let go only if the new one was taken; refused ones are named | desktop/main.js:561-589; preload.js:16 | native/src/desktop.rs:497 (`keys`), ui/settings.rs:1177 (`refused` shown), ui.rs:1400 (`take_keys`) | present | a key the system refuses is not kept, the one before stays (`take_keys`) |  |
| The rule for such a key: a letter, digit or F-key with Control, Alt or Super, or an F-key alone | desktop/main.js:563-568 | native/src/desktop.rs:539 (`global_name`), ui/settings.rs:1264, 1215 (`settings.keys.unusable`) | present |  |  |
| The taskbar icon blinks while the window is away (`flash`), and stops when it is focused | desktop/main.js:635-640, 692; preload.js:18 | native/src/attention.rs:70 (`flash`: X11, Wayland activation, Windows `FlashWindowEx`), ui.rs:2723, 3913, ui/settings.rs:1539-1564 (five switches) | present |  |  |
| The window wears the theme's ground before the page has loaded (`look.json`) | desktop/main.js:642-662 | native/src/main.rs (the theme is read before the window is made) | n/a | | |
| Window 1100 × 760 at first | desktop/main.js:664-666 | native/src/main.rs:231-235 (1400 × 860, at least 720 × 480) | present | neither keeps its size and place between runs |  |
| Links open in the system's browser, `http` and `https` only; the window never leaves the app | desktop/main.js:680-691 | native/src/ui/rich.rs:273, ui/markup.rs:95-99 (`http`, `https` only) | present |  |  |
| Its own check (`runChecks`, `desktop/check.mjs`) | desktop/main.js:699-1142 | native/e2e.sh, tests/e2e.rs, tests/look.rs | present | | |

## Inventory: app level and protocol (web client vs native client)

Read in full on the web side: `client/src/App.svelte`, `main.ts`, `lib/app.svelte.ts`, `lib/server.svelte.ts`, `lib/protocol.ts`, `lib/frames.ts`, `lib/address.ts`, `lib/retry.ts`, `lib/attention.ts`, `lib/copy.ts`, `lib/sounds.svelte.ts`, `lib/settings.svelte.ts`, `lib/identity.ts`, plus the parts of `voice.svelte.ts`, `ConnState.svelte`, `Welcome.svelte` that these call. Native side verified in code (`core/src/wire.rs`, `session.rs`, `state.rs`, `native/src/net.rs`, `ui.rs`, `ui/*.rs`, `desktop.rs`, `store.rs`), not from `RELEASE.md`. Nothing was built or run.

Abbreviations: `srv` = `client/src/lib/server.svelte.ts`, `app` = `client/src/lib/app.svelte.ts`, `voice` = `client/src/lib/voice.svelte.ts`, `proto` = `client/src/lib/protocol.ts`. Native paths are under `native/src/` unless they start with `core/`.

Status words: **present**, **partial**, **absent**, **in work** (another session is building it; the state described is what is in the tree now), **n/a** (a thing of the browser that a native program has no counterpart for).

Sizes: S = under about 50 lines and certain; M; L.

### Table A — protocol

#### A1. Frames the web client sends

| Frame/endpoint | Web (file:line, user action) | Core/native (file:line) | Native UI control (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|---|
| `hello` | srv:891, every connection attempt | core/session.rs:195 | automatic | present | | |
| `auth` (user, sig, name, host, invite?, claim?) | srv:1719, after the challenge checked out | core/session.rs:243 | automatic; invite/claim from Add server (ui/dialogs.rs:470), the invite field (ui/dialogs.rs:492), `--invite/--claim` (main.rs) | present | | |
| `send` (v1 and v2 with `meta`) | srv:2302, composer send / retry (srv:2865) / game invitation (app:938) | core/session.rs:393; `Cmd::Say` net.rs:83 | ui/chat.rs:1555, 2200, 4192 | present |  |  |
| `edit` | srv:2874, edit own message | core/session.rs:426; `Cmd::Edit` | ui/chat.rs:1424 (`Cmd::Edit`); a refused edit: net.rs:2277 `Update::EditRefused`, ui/chat.rs:1772 (`edit_refused`: the text comes back into the composer) | present | - |  |
| `delete` | srv:3282, delete message | core/session.rs:483; `Cmd::Delete` | ui/dialogs.rs:590 | present |  |  |
| `react` | srv:2884, add / take back a reaction | core/session.rs:444; `Cmd::React` | ui/chat.rs:4155, ui/emoji.rs:208 | present |  |  |
| `reactions_get` | srv:2949, automatic for messages on screen (who reacted, checked) | core/wire.rs:163 (request exists), verified on arrival core/session.rs:1208 | ui/chat.rs:2605-2613 (`watch_reactions`), ui/reacted.rs (one request at a time, answers kept) | present | - |  |
| `history` (newest / before / after / around) | srv:2205, 2220, 2234, 2252: open channel, scroll up, scroll down after a jump, jump to message | core/wire.rs:148 | ui/chat.rs:675, 1971, 2001, 2635 | present |  |  |
| `messages_get` | srv:1929, reply previews not in the log | core/wire.rs:159 | ui/chat.rs:1331 | present |  |  |
| `members_get` | srv:1942, names of authors who are not members | core/wire.rs:203 | ui/chat.rs:1317 | present |  |  |
| `read` (reading a channel) | srv:3133, 400 ms after reading | core/wire.rs:166 | ui/chat.rs:866 (`mark_read`), 941 (`tell_read`) | present | Told at most once a second (`READ_EVERY`), the newest mark last |  |
| `read` (first sight of a channel at `ready`) | srv:1861: a channel the server has no position for is set read up to its newest and the server told | — | ui.rs:553 (`readmarks::settle`), readmarks.rs | present | on a server with `read` the server is told; without `read` it is kept here (store.rs:837 `save_read_marks`) |  |
| `notify_set` | srv:765, notification level per server / channel | core/wire.rs:170 | ui/dialogs.rs:1976 | present |  |  |
| `dm_open` | srv:3372, "Message" on a member | core/wire.rs:174 | ui/members.rs:1259, ui/inbox.rs:138 | present |  |  |
| `dm_archive` | srv:3425, archive / unarchive a conversation; also once at `ready` to move a local archive (srv:1894) | core/wire.rs:187 (`Request::DmArchive`) | ui/inbox.rs:147-155 (`set_archived`), offered where the server lists `archive` (ui/inbox.rs:285) | present | - |  |
| `dm_policy` | srv:3433, "anyone may write to me" switch | core/wire.rs:181 | ui/dialogs.rs:1567 | present | | |
| `block` | srv:3429, block / unblock a person | core/wire.rs:177 | ui/members.rs:429 | present | | |
| `poke` | srv:3393, poke from a member's card | core/session.rs:466; `Cmd::Poke` net.rs:194 | ui/members.rs:619 | present | | |
| `set_name` | srv:3148, name changed in settings (app:857) | net.rs:2187 (`Cmd::SetName`) | ui/settings.rs:236, ui.rs:4091 (welcome) | present |  |  |
| `set_avatar` | srv:3153, picture chosen / removed; also at `ready` where the server has none (app:114) | net.rs:1821 (at online), 2223 (`Cmd::SetAvatar`) | ui/settings.rs:271, 526 | present |  |  |
| `set_icon` | srv:3157, server picture (server settings) | core/wire.rs:199 | ui/dialogs.rs:2986, ui/settings.rs:277 | present |  |  |
| `set_card` | srv:1580, picture behind the own card; at `ready` (app:795) | core/wire.rs:336 | net.rs:2379 (`Cmd::SetCard`, to every server that takes cards), 1918 (`card_owed`: at `ready`, `syncCard`); ui/card.rs:251 (`card_section`) | present | built with the cards: chosen, cut (`ui/card.rs:116`, `make_card`, off the window's thread), changed and removed in the profile; brought to a server that was away when it said who we are | |
| `case_open` | srv:1586 | core/wire.rs:310 | ui/cases.rs:746 | present | - |  |
| `case_wear` | srv:1602 | core/wire.rs:312 | ui/cases.rs:775 | present | - |  |
| `case_drop` | srv:1608 | core/wire.rs:317 | ui/cases.rs:788 | present | - |  |
| `case_craft` | srv (`fuse`) | core/wire.rs (`Request::CaseCraft`) | ui/fuse.rs (`fuse_ask`) | present | - |  |
| `presence_get` | srv:3184, a member's card open | core/wire.rs:206 | ui/members.rs:333, ui.rs:2953 (every 4 s while the card is open) | present |  |  |
| `active` | srv:3189, any key or pointer press or speaking, at most every 30 s (app:835-840, App.svelte:49-52, 69) | core/wire.rs:202 (variant exists) | ui.rs:3962 (`note_active`, on a key or a click) | present | keys, clicks and speaking into an open microphone (ui.rs `speaking_is_activity`), twice a minute at most |  |
| `member_info` | srv:3355, moderation dialog | core/wire.rs:209 | ui/dialogs.rs:189 | present |  |  |
| `invite_list` | srv:3337, 3319 | core/wire.rs:212 | ui/dialogs.rs:1093, 2239 | present |  |  |
| `bans_get` | srv:3341, 3301, 3306 | core/wire.rs:213 | ui/dialogs.rs:238, 1092, 2238 | present |  |  |
| `audit_get` (with `before`) | srv:3349-3351 | core/wire.rs:214 | ui/dialogs.rs:2240, 2471 | present |  |  |
| `acl_get` | srv:3450 | core/wire.rs:220 | ui/dialogs.rs:292, 1115 | present |  |  |
| `files_list` | srv:2693, file browser | core/wire.rs:254 | ui/dialogs.rs:1045, 1136, 3223 | present |  |  |
| `file_begin` | srv:2734, each upload (thumbnail, then file) | net.rs:2637 | `Cmd::Upload` ui/chat.rs:2092, 2136 | present |  |  |
| `file_cancel` | srv:2750, upload failed or aborted | net.rs:2048, 2758 | `Cmd::CancelUpload` ui/chat.rs:809, 2930 | present |  |  |
| `eph` | srv:2383, ephemeral message | core/session.rs:542; `Cmd::Ephemeral` | ui/chat.rs:3415 | present |  |  |
| `eph_piece` | srv:2394 | core/session.rs:560; net.rs `eph_next` | automatic | present | | |
| `eph_cancel` | srv:2425, stop sending / dismiss | core/session.rs:571; `Cmd::EphCancel` | ui/chat.rs:3439, 3465 | present |  |  |
| `sound_add` | srv:3168 | core/wire.rs:257 | ui/soundboard.rs:744 | present |  |  |
| `sound_update` | srv:3172 | core/wire.rs:264 | ui/soundboard.rs:541 | present |  |  |
| `sound_delete` | srv:3176 | core/wire.rs:271 | ui/soundboard.rs:566 | present |  |  |
| `sound_slots` | srv:3180 | core/wire.rs:274 | ui/dialogs.rs:3106 | present |  |  |
| `voice_join` | voice:1168 | core/voice.rs:872; `Cmd::JoinVoice` | ui.rs:3100 | present |  |  |
| `voice_sdp` | voice:977 | core/voice.rs:1120 | automatic | present | | |
| `voice_leave` | voice:1241 | core/voice.rs:1009, 1129; `Cmd::LeaveVoice` | ui.rs:1392, 3086, ui/sidebar.rs:913 | present |  |  |
| `voice_state` | voice:1694 | core/voice.rs:964, net.rs:3274 | ui.rs:2380-2388 | present | | |
| `screen_start` | voice:534, 619, 1001 | core/voice.rs:970, net.rs:2104, 3526, 3599 | `Cmd::Share` ui.rs:2059 | present | | |
| `screen_stop` | voice:575 | core/voice.rs:974, net.rs:2114, 3525, 3737 | ui.rs:2059 | present | | |
| `screen_watch` | voice:637 | core/voice.rs:981, net.rs:2284 | `Cmd::Watch` ui.rs:1671, 3142, 3185 | present | the request works; what a watched screen costs is cut down (`stage.rs` `wants`/`put`, `schatter_video::Yuv::to_rgba`) |  |
| `camera_start`, `camera_stop` | camera.svelte.ts | core/voice.rs (`start_camera`, `stop_camera`) | `Cmd::Camera(Show)` net/camera.rs | present | | |
| `camera_snap` | camera.svelte.ts, still.ts | core/voice.rs (`send_still`) | net/camera.rs, still.rs | present | every half minute, from the camera's own pictures | |
| `layers` with `screen_start` and `camera_start`, `layer` with `watch` | voice.svelte.ts, sizes.svelte.ts | core/voice.rs (`start_screen_in`, `start_camera_in`, `watch_in`) | net/sizes.rs (`ask_screen`, `ask_camera_as`, `ask_watch`) | present | sends two sizes, `l` and `h`; the web client three of a camera | |
| `watch` (kind `camera`) | camera.svelte.ts | core/voice.rs (`watch_camera`) | `Cmd::Camera(Watch)` ui/cameras.rs | present | | |
| `table_join` | srv:1638, invite to / join a game | core/session.rs:609; `Cmd::Invite`, `Cmd::JoinTable` | ui/game.rs:235, 262 | present |  |  |
| `table_leave` | srv:1643 | core/session.rs:618; `Cmd::LeaveTable` | ui/game.rs:129, 145 | present |  |  |
| `table_send` | srv:1651 | core/session.rs:628 | automatic (the game) | present | | |
| `act` (signed action, wrapper) | srv:3208 | core/session.rs:577-591; `Cmd::Act` net.rs:110 | ui.rs:3284 (`Client::act`) | present |  |  |
| `act` `leave` | srv:3493 | core/wire.rs:354 | ui/dialogs.rs:597 (menu ui/sidebar.rs:1129) | present |  |  |
| `act` `role` | srv:3260 | wire.rs:355 | ui/members.rs:928, 954, 986 | present |  |  |
| `act` `timeout` (set / end) | srv:3287 | wire.rs:359 | ui/dialogs.rs:2193, ui/members.rs:1071 | present |  |  |
| `act` `kick` | srv:3291 | wire.rs:365 | ui/dialogs.rs:2198 | present |  |  |
| `act` `ban` (until, reason, purge, block_addr) | srv:3294-3300 | wire.rs:370 | ui/dialogs.rs:2202 | present |  |  |
| `act` `unban` | srv:3305 | wire.rs:381 | ui/dialogs.rs:2316 | present |  |  |
| `act` `voice_mute` | srv:3310 | wire.rs:384 | ui/members.rs:1047 | present |  |  |
| `act` `voice_kick` | srv:3314 | wire.rs:388 | ui/members.rs:1059 | present |  |  |
| `act` `invite_create` | srv:3244-3248 | wire.rs:394 | ui/dialogs.rs:629 (`made_invite`: a link made here and good for over half its time is shown again), 645, 659 (`make_invite`) | present | - |  |
| `act` `invite_revoke` | srv:3318 | wire.rs:391 | ui/dialogs.rs:2404 | present |  |  |
| `act` `channel_create` | srv:3212 | wire.rs:400 | ui/dialogs.rs:810 | present |  |  |
| `act` `channel_delete` | srv:3216 | wire.rs:406 | ui/dialogs.rs:581 | present |  |  |
| `act` `channel_update` (name, topic, position) | srv:3437, 3446 | wire.rs:419 | ui/dialogs.rs:737, 2931, 2941 | present |  |  |
| `act` `acl_set` | srv:3455 | wire.rs:428 | ui/dialogs.rs:2850, 2880 | present |  |  |
| `act` `group_create` | srv:3460 | wire.rs:433 | ui/dialogs.rs:796 | present |  |  |
| `act` `group_delete` | srv:3464 | wire.rs:445 | ui/dialogs.rs:2532 | present |  |  |
| `act` `group_member` | srv:3468 | wire.rs:448 | ui/members.rs:1013 | present |  |  |
| `act` `group_update` | not sent by the web either (proto:265-266) | wire.rs:438 | none | n/a | | |
| `act` `server_update` (name) | srv:3220 | wire.rs:453 | ui/dialogs.rs:767 | present |  |  |
| `act` `server_update` (invites_by) | srv:3323 | wire.rs:453 | ui/dialogs.rs:2336 | present |  |  |
| `act` `tables` | srv:3333 | wire.rs:460 | ui/dialogs.rs:3047, ui/game.rs:464 | present |  |  |
| `act` `cases` (on / group) | srv:1619, 1624 | wire.rs:465 | ui/cases.rs:1099 | present | - |  |
| `act` `case_gift` | srv:1614 | wire.rs:472 | ui/cases.rs:849 | present | - |  |
| `act` `file_move` | srv:2709 | wire.rs:409 | ui/dialogs.rs:851, 865, 901 | present |  |  |
| `act` `file_delete` | srv:2714 | wire.rs:415 | ui/dialogs.rs:601 | present |  |  |
| legacy `channel_create`, `channel_delete`, `server_rename`, `invite_create`, `set_role` (unsigned, for servers without `act`) | srv:3198-3201, 3212, 3216, 3220, 3245, 3260 | **not in core** (`Request` has none of them) | native always sends `act`; only "Leave" is hidden without `act` (ui/sidebar.rs:870) | present | core `Handle::act_unsigned` sends the older unsigned frames to a server without `act` (net.rs, "A server from before signed actions") |  |

#### A2. HTTP endpoints the web client calls

| Frame/endpoint | Web (file:line, user action) | Core/native (file:line) | Native UI control (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|---|
| WebSocket `{base}/ws` | srv:632, 871 | core/session.rs:181 (`Session::connect`) | automatic | present | | |
| `GET /api/info` (the page's own build changed → "reload") | app:241, at start, on every `ready`, every 5 minutes | — | — | n/a | Browser only: the native program is not served by a server | |
| `GET /api/avatar/{hash}` (member pictures, server icon, card picture) | srv:792 (`pictureUrl`), 800, 1562 | fetch.rs:89 (`Wanted::Avatar`) | ui.rs:3055 (`face`), `Cmd::Fetch` ui.rs:2979; the picture behind a card ui/cases.rs:898 | present | - |  |
| `GET /f/{hash}/{name}?k={file_key}` (thumbnails, originals, media; hashed against the signed hash) | srv:2626, 2635-2644, 2647-2673 | fetch.rs:91-95, net.rs:3028 | `Cmd::Fetch`, `Cmd::Download` ui/rich.rs:819; image viewer ui/viewer.rs | present | images, GIFs, sound and films (H.264, VP8, VP9, AV1 in MP4, QuickTime, Matroska, WebM: `film/`) play; HEVC is a download |  |
| `PUT {ticket url}?at={offset}` (upload in pieces; 201/204/409/404/422 handled) | srv:2764-2786 | fetch.rs:634-673 (`ticket_path`, `send_pieces`) | `Cmd::Upload` | present | Upload error words are the slice of chat/files | |
| `GET /api/file/{file}` (soundboard sound) | components/Soundboard.svelte:67 | net.rs:2510 | `Cmd::PlaySound` ui/soundboard.rs:214, 271 | present |  |  |
| `/desktop/{file}` (the app's package: link in the notice; Electron loads it itself via `desktop.update`) | proto:85-98 (`desktopOffer`), app:281-296, App.svelte:119-153 | offer.rs:62 (reads `info.native`, same rules), update.rs (download, check, install) | ui.rs:4395 (`load_update`), 4428 (`update_progress`), ui/settings.rs:1977 (Settings → About), update.rs | present | Replaces itself only for an AppImage or the Windows installer; other builds keep the link to the browser |  |
| game modules (`fetch(URLS[id])`, bundled with the page) | lib/game/session.svelte.ts:60 | bundled in the program (`play.rs`) | — | present | | |
| rnnoise wasm (`fetch(rnnoiseUrl)`) | voice:1740 | built in (`schatter_gate`) | — | present | | |

#### A3. Frames the web client handles

| Frame/endpoint | Web (file:line, what it does) | Core/native (file:line) | Native UI shows the result (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|---|
| `challenge` | srv:1694-1724: version check, server proof, pin check, sends `auth` | core/session.rs:202-227 | status / error screen ui/dialogs.rs:2951 | present | Words differ, see B (errors) | |
| `ready` (first and resync) | srv:1738-1881 | core/session.rs:253, 1069-1082; core/state.rs:277; net.rs:1631; ui.rs:1163-1213, 1498-1503 | everything; DM archive ui/inbox.rs, cases ui/cases.rs:459 | present | - |  |
| `error` during login (`invite_required`, `rate_limited`, others, claim tried once) | srv:1079, 1084-1104 | core/session.rs:227, 254; net.rs:1853, 1868 | ui/dialogs.rs:3690-3705 (invite field; `core.conn.inviteInvalid` for a code that was tried), 3728 (failed) | present | - |  |
| `error` after login, by `ref`: message not sent | srv:1472 (`markFailed`) | — | ui.rs:1876-1878 | present | | |
| `error` ref = ephemeral / upload ticket | srv:1424-1431 | net.rs:1755-1767 | ui.rs:1879-1885 | present | | |
| `error` ref = `case_open` | srv:1432-1437 | — | ui/cases.rs:542 | present | - |  |
| `error` ref = `case_craft` | srv (`onFrame`, `error`) | — | ui/cases.rs (`cases_frame`), ui/fuse.rs (`fuse_refused`) | present | - |  |
| `error` ref = leave act | srv:1438 | — | ui.rs:1886 (`acting.remove`) | present | | |
| `error` ref = table | srv:1439-1443 | net.rs:1682-1693 | game panel | present | | |
| `error` ref = poke | srv:1444-1449 (`people.poke.failed`) | — | ui.rs:1851-1866 | present | | |
| `error` for a reactions fetch (`not_found`, `rate_limited`) | srv:1453-1459 | — | ui.rs (`Frame::Error`: `reacted.refused`) | present | `not_found` for a message that was deleted meanwhile is quiet and ends the fetch (`Reacted::deleted`, `refused`); `rate_limited` gives the fetch up for now (counted, a rest of five seconds) and is said like any refusal, as the web does | |
| `error` code `kicked` / `banned` | srv:1462-1465: fatal, no reconnect, the server's words stay on the screen | net.rs:2050 (`removed`), 2112 (`removed_why` words) | `ConnStatus::Failed` with the server's words, no retry (`conn.retry_at = None`); the error screen ui/dialogs.rs:3728 | present | - |  |
| `error` ref = jump target | srv:1466-1471 (back to the present) | — | ui.rs (`Frame::Error`, `Server::jumping`), ui/chat.rs (`jump`, `jump_present`) | present | A jump asks for a page around the message and notes it (`jumping`); an `error` that names that message returns the channel to the present and puts the mark away, and says the refusal as a notice, as the web does; a page that came, or a new `ready`, ends the wait | |
| `error` ref = edit | srv:1473-1479 | — | ui/chat.rs:1772 (`edit_refused`: the text comes back into the composer) | present | - |  |
| `error` ref = invite act | srv:1480-1486 (`inviteError` in the dialog) | — | ui.rs:2489-2500: the notice, and the invite dialog may ask again (`d.asked = false`) | present | said in the invite dialog, where the link would have been, in the server's words (ui.rs, `d.error`) |  |
| `error` `rate_limited` without ref | srv:1488-1490 (pages stop "loading") | — | native/src/ui.rs (`Frame::Error`: clears `paging`) | present | built with this inventory | |
| `error` ref = `voice_join` / `screen_start` | srv:1493-1497 | net.rs:1699-1721 | voice panel | present | | |
| `error` otherwise → toast | srv:1498 | — | ui.rs:1889 (`say_notice`) | present | Said on the server it came from and shown only while that server is open (`Server::notice`); what the program says of itself (settings not saved) on every server. What was done (a poke sent, a file saved, a name set) is a status in the second tone, not an error | |
| `message` | srv:1946-1989 | core/session.rs:1195; core/state.rs:381 | ui.rs:2085-2200 (`Frame::Message`) | present | the mention count asks for a signed message and an author not blocked, as the web does (`ui.rs`, `Frame::Message`) | |
| `history` | srv:2094-2158 | core/state.rs:396 | ui/chat.rs | present | | |
| `messages` | srv:1198-1209 (previews, each signature-checked) | core/session.rs:1199 (checked) | ui.rs:1763-1776 | present | | |
| `edited` | srv:1210-1245 | core/state.rs:462 | chat rows | present | | |
| `reaction` | srv:1246-1277 (+ `reactedToMine` → inbox, notification) | core/session.rs:1218; core/state.rs:537 | counts in chat; bell entry and notification ui/inbox.rs:875 (`reacted`) | present | - |  |
| `reactions` | srv:1278, 2981-3020 | core/session.rs:1208 | ui.rs:2475 (`s.reacted.answer`), ui/reacted.rs | present | - |  |
| `deleted` | srv:1303-1320 (signature of the deleter checked) | core/session.rs:1234; core/state.rs:484 | ui.rs:1777-1784 | present | | |
| `purged` | srv:1321-1329 | core/state.rs:500 | chat rows | present | | |
| `read` | srv:1182-1192 | core/state.rs:374 | ui.rs:1622-1626 | present | | |
| `notify` | srv:1193-1197 | — | ui.rs:1785-1792 | present | | |
| `acl` | srv:1113-1116 | — | ui/dialogs.rs:847 | present | | |
| `dm` | srv:1117-1132 | core/session.rs:1192; core/state.rs:354 | ui.rs:1797-1802 | present | `archived` is used (ui.rs:438 `dms(archived)`) |  |
| `dm_settings` | srv:1133-1136 | — | ui.rs:1793-1796 | present | | |
| `poke` | srv:3403-3416 | core/session.rs:1153 (signature) | ui.rs:1529-1539, 1898-1927; ui/members.rs:628 | present | | |
| `poked` | srv:1140-1145 | — | ui.rs:1540-1549 | present | | |
| `member` (also `gone`) | srv:1281-1291 | core/state.rs:294-309 | member list | present | `card`, `skin` drawn (ui/cases.rs:898) |  |
| `members` | srv:1292-1294 | core/state.rs:310 | names | present | | |
| `channel` | srv:1355-1373 | core/state.rs:318-337 | sidebar | present | | |
| `channel_deleted` | srv:1374-1390 | core/state.rs:338 | sidebar; ui.rs:1444-1452 picks another channel | present | | |
| `server` | srv:1391-1396 (other id → connection ended, `core.conn.identityMismatch`) | core/session.rs (first `ready` of another id: the connection ends, `core.conn.identityMismatch`; a later `server` of another id: `Event::Forged`, then `Closed::Remote`, `core/tests/hostile.rs`) | name, features | present | A later `server` frame naming another id than the one proved is not passed on and ends the connection (the web ignores such a frame; the core holds the server to what it proved) | |
| `invite` | srv:1397-1402 | — | ui.rs:1816-1822 | present | | |
| `acted` | srv:1295-1302 (leave confirmed; file lists refreshed) | — | ui.rs:1808-1815, ui/dialogs.rs:836, 858 | present | | |
| `invites` | srv:1330 | — | ui/dialogs.rs:817 | present | | |
| `bans` | srv:1333 | — | ui/dialogs.rs:814 | present | | |
| `audit` | srv:1336-1347 | core/session.rs:1242 (verified) | ui/dialogs.rs:820 | present | - |  |
| `member_info` | srv:1351-1354 | — | ui/dialogs.rs:898 | present | | |
| `presence` | srv:1348 | — | ui.rs:1803-1807 | present | | |
| `files` | srv:1174-1178 | — | ui/dialogs.rs:866 | present | | |
| `file_changed` | srv:1167-1173 | core/state.rs:525 | ui/dialogs.rs:889 | present | | |
| `file_ticket` | srv:1164 | net.rs:1722 | upload | present | | |
| `eph` | srv:2481-2550 | core/session.rs:1175; net.rs:1726 | ui.rs:1629-1731 | present | | |
| `eph_sent` | srv:1152 | net.rs:1737 | ui.rs:1732-1740 | present | | |
| `eph_piece` | srv:2552-2569 | net.rs:1733 | ui.rs:1332-1379 | present | | |
| `eph_ack` | srv:1155 | net.rs:1744 | — | present | | |
| `eph_end` | srv:2600-2620 | net.rs:1748 | ui.rs:1741-1755 (`eph_reason` ui.rs:118) | present | | |
| `voice_state` | srv:1403-1410 | core/state.rs:363 | ui.rs:1983-2008 | present | | |
| `voice_answer`, `voice_offer` | srv:1411-1416 | core/voice.rs:903-907 | — | present | | |
| `screen_codecs` | srv:1417-1419; voice:971, 1538 | core/wire.rs:1343 | net.rs:2065, 4058 (`screen_codecs`), 4746 (`SENDS`, `Codecs`, `names`: the web client's `codecKey`) | present | what every viewer who had trouble can show is kept for the call; the share goes on in VP8 by changing its encoder, without asking the server for new slots (the web client starts its share again, since a browser picks the codec from the offer); nothing left, the sharer is told once a share (`native.share.noCodec`) | |
| `camera_codecs` | voice.svelte.ts | core/wire.rs | net/camera.rs | present | as `screen_codecs` | |
| `camera_snap` | camera.svelte.ts, still.ts | core/wire.rs (`read_still`) | net/camera.rs (`still_came`), still.rs, stage.rs (64) | present | | |
| `layers_wanted` | voice.svelte.ts, camera.svelte.ts | core/wire.rs | net/sizes.rs (`layers_wanted`), crates/share (`How::large`, `How::small`) | present | | |
| `layer_shown` | sizes.svelte.ts | core/layers.rs (`Sizes`) | net/sizes.rs (`layer_shown`) | present | | |
| `line` | sizes.svelte.ts (`onLine`) | core/wire.rs | — | n/a | what this line loses the core measures itself (`Link::lost_in`); a browser cannot | |
| `voice_closed` | srv:1420 | core/voice.rs:908; net.rs:3825-3830 | voice panel | present | | |
| `table` | srv:1655-1669 | core/session.rs:755; net.rs:1666 | game | present | | |
| `table_data` | srv:1672-1692 | core/session.rs:772; net.rs:1654 | game | present | | |
| `cases` | srv:1506-1515 | core/session.rs:1133 (mended), not used | ui/cases.rs:459 | present | - |  |
| `case_opened` | srv:1516-1523 | core/session.rs:1148, not used | ui/cases.rs:485 | present | - |  |
| `case_crafted` | srv (`onFrame`) | core/session.rs, wire.rs (`Frame::CaseCrafted`) | ui/fuse.rs (`fuse_answered`) | present | - |  |

### Table B — app-level behaviour

| Behaviour | Electron/web (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| **Keyboard** | | | | | |
| Any key or pointer press counts as "active" | App.svelte:69 → app:835 | ui.rs:3962 (`note_active`), called at ui.rs:3983 (key) and 3615 (pointer) | present | - |  |
| Escape closes the open dialog / menu / card | components/Modal.svelte:48, lib/actions.ts:19-28, PersonCard.svelte:346 | ui.rs:2815, 3042-3058 (`cancel`) | present | | |
| Tab kept inside an open dialog | Modal.svelte:25-40 | Rune's focus order; dialogs are overlays (not verified to trap) | present | tried in tests/look.rs (a hundred Tab and Shift+Tab presses stay inside) |  |
| Landmarks: the servers (`<nav>`, named), the middle (`<main>`), the members (`<aside>`) | App.svelte:89, 105; ServerRail.svelte:8 | ui/rail.rs (`rail`: `role navigation`, `sidebar.rail.servers`), ui.rs (`main_view`: `role main`), ui/members.rs (`members`: `role complementary`) | present | a screen reader lists them; F6 and Shift+F6 go from one to the next, as browsers do (Rune's `cycle_landmark`); `e2e.rs` goes to a pane with Shift+F6 |  |
| A menu closed with Escape or by an entry gives the keys back to what opened it | PersonCard.svelte (`restore`) | ui.rs (`poll`: `menu_opener`; a press outside it, `menu_pressed_away`, leaves them where it put them) | present | they went to the line to write in where Rune had handed them on to the members as the menu went; `e2e.rs` opens a channel's menu with the Menu key, closes it with Escape and opens it again with Shift+F10. On the CI's virtual display (after `tests/shell.rs` on the same display) xdotool's Shift+F10 comes with Alt held too (`TRACE key Function(10) shift=true alt=true`), which is not the menu's key, as in a browser; there the step checks with the Menu key, and prints the display's modifiers |  |
| Push-to-talk key (key down / up in the window, released on blur); a key that writes does not talk in a text field | voice:367-369, 1697; keys.ts (`isWriting`) | ui.rs:2805, 2868-2882, 2784 (`key_left`) | present | | |
| Global mute / deafen keys outside the window | app:311-315, 345, 355-361 (Electron `setKeys`, `onKey`) | desktop.rs:497 (`keys`), ui.rs:1398 (`take_keys`), ui.rs:1388-1389 (only in a call) | present | - |  |
| Keys refused by the system are shown | app:249, 313 | desktop.rs:497 returns the refused keys; ui.rs:1402 keeps them only in the open settings dialog (`d.refused`) | present | a refused key is named and not kept; the one before stays |  |
| Lightbox keys (arrows, + - 0, Escape) | components/Lightbox.svelte:225-253 | ui/viewer.rs:323 (`viewer_key`: arrows, + - 0), Escape in `cancel` (ui.rs:4566) | present | - |  |
| Settings: capturing a key to choose it | components/SettingsDialog.svelte:344 | ui.rs:2802 (`captured`) | present | | |
| Native-only window keys (Ctrl+J/M/D/G/E, Ctrl+Shift+S/W/P/O/G/K, Ctrl+, Ctrl+Tab, Ctrl+PageDown, Ctrl+Q) | none on the web | ui.rs:4021-4051 | n/a | Native has more than the web here |  |
| **Title, badge, icon** | | | | | |
| Window / tab title `(N) Schatter` with the mentions waiting | App.svelte:32-34, attention.ts:40-43 | ui.rs:3811 (`tx.set_title`) | present |  |  |
| Title blinks `● New activity` (browser) / taskbar icon flashes (Electron `flash`) on chosen events while unfocused | app:385-399, attention.ts:8-37, `core.attention.title` | attention.rs (`should_blink`, `flash`: X11 demands attention, Wayland activation, Windows `FlashWindowEx`), ui.rs:2722 (`attend`), switches ui/settings.rs:1539-1565; stops when the window is in front | present | - |  |
| Tray / dock unread count (`setUnread(mentionTotal)`) | app:327 | ui.rs:3827 (`desk.show(voice, waiting > 0, …)`) | present | A dot, not a number, as Electron's tray |  |
| Tray shows voice state off / live / muted / deaf | app:322-325 | ui.rs:3827 | present |  |  |
| The tray says beside how one is in voice whether the camera is on and the screen shared (`core.desktop.camera`, `screen`, `both`) | app.svelte.ts (`setWords`) | ui.rs (`tray_words`) | present | where a desktop shows no words at a tray icon (GNOME), neither client's are seen |  |
| Tray words in the language in use | app:329-343 (`core.desktop.*`) | ui.rs:3304 (`tray_words`); the note at the first close to the tray ui.rs:3950 (`close_asked`, `core.desktop.tray`) | present | - |  |
| Favicon gets a red dot while the microphone or screen is sent | App.svelte:55-59 | — | n/a | The tray carries it | |
| **Notifications** | | | | | |
| Message notification: level `all` → every message, `mentions` → pings and DMs, `none` → nothing; only when notifications are on and the window is not focused | app:402-427 | ui.rs (`frame`: `Frame::Message`, notify) | present | A message of files alone names them. None while the window is focused, whatever channel or server is in view, as the web does (app:406); the bell lists it | |
| Notification title `{author} in {where}`, `#channel · server` / `a direct message · server` | app:410-414 | ui.rs:1576-1594 | present | | |
| Body is the text (200 chars) or, with previews off, "New message" | app:415-417 (`notifyPreview`) | ui.rs:1589-1595, 1932-1936 | present | | |
| Ephemeral message: notified without its text | app:543-565 | ui.rs:1692-1722 | present | | |
| Poke: tone, notification `{name} pokes you · {server}`, body the line or `people.poke.noText` | app:511-537 | ui.rs:1898-1927 (at most one every two seconds) | present | | |
| Reaction to a message of mine: notification if `notifyReactions` | app:449-484, `chat.inbox.reactionNotify` | ui/inbox.rs:875-940 (`reacted`: bell entry, and a notification if `notify_reactions`), ui/settings.rs:1503 | present | - |  |
| Click on a notification: window to front, server and channel opened (reaction: jump to the message) | app:421-426, 349-354 (`onOpen`), 477-483 | desktop.rs:119-158 (`ActionInvoked`), ui.rs:997-1012 | present | | |
| One notification per message across tabs (`tag: m.id`) | app:419-420 | one window; `tag` is a counter (ui.rs:1939) | n/a | | |
| Notifications on Windows | Electron `desktop.notify` | desktop/windows.rs:120 (`post`: toasts by `Windows.UI.Notifications`), desktop.rs:165 | present | Tested on GitHub's Windows runner; not yet seen on a Windows desktop (header of desktop/windows.rs) |  |
| Notification permission asked in the browser | settings | — | n/a | | |
| Bell list (inbox) of mentions, DMs, reactions, pokes; open entry; read all | app:83, 430-443, 487-508 | ui/inbox.rs (bell, list, open an entry, read all), inbox.rs, store.rs:803-821 (`inbox.json`) | present | - |  |
| **Sounds** | | | | | |
| Tones for someone joining / leaving my voice channel, a share starting | voice:1061-1071, 1870-1911 | ui.rs:1983-2008, net.rs:275-300 | present | | |
| Tone for my own join / leave | voice:424, 1310 | ui.rs:1245-1265 | present | | |
| Poke tone (knocks twice) | app:512 | ui.rs:1908, net.rs:286-292 | present | | |
| Tones for my own mute / unmute / deafen / undeafen | voice:433, 449, 1896-1899 | — (`Tone` has Join, Leave, Stream, Poke only: net.rs:275-281) | present | built with this inventory | |
| `sounds` switch and `cueVolume` gate all tones | voice:1871, 1901 | ui.rs:2010-2023 | present | | |
| Game sounds on / off for the session | app:88, 1057 | ui.rs:2856 (`toggle_game_sound`) | present | | |
| Own soundboard sounds kept on this device (5 MB each) | sounds.svelte.ts:13-86 (IndexedDB) | store.rs:905-987 (`own_sounds`, `add_own_sound`, `remove_own_sound`), ui/soundboard.rs:672 | present |  |  |
| **Presence and focus** | | | | | |
| Activity told to the servers (keys, clicks, speaking), at most every 30 s, only with feature `presence` | app:835-840, App.svelte:49-52, srv:3188 | ui.rs:3962 (`note_active`) | present | keys, clicks and speaking (ui.rs `speaking_is_activity`) |  |
| Focus tracking: focus / blur / visibility; "viewing" = focused, this server, this channel, no dialog | app:73, 108-109, 189-201 | ui.rs (`frame`: `viewing = active && window_active && dialog.is_none()`), ui/chat.rs (`mark_read`: only what is in view, window in front, no dialog) | present | The same for counting and for reading, as the web's `isViewing` | |
| Mark as read on focus, on selecting a channel, on closing a dialog, on a message arriving in the viewed channel | app:192, 572-575, 671-674; srv:1978, 3144 | ui.rs:2781, ui/chat.rs:405-446, 458 | present | | |
| Not read while looking at an older place after a jump (`moreAfter`) | srv:1978, 2151 | ui/chat.rs:414, 437 (`newer_missing`) | present | | |
| Read position told to the server and to my other devices (`read` both ways) | srv:3114-3136, 1182 | ui/chat.rs:437-445, ui.rs:1622 | present | | |
| Read positions kept locally for servers without `read` (`schatter.read.{id}`) | srv:1837, 1859-1864, 3087-3096, 3122-3125 | readmarks.rs (`settle`), ui.rs:553, ui/chat.rs:907, store.rs:829-870 (`read_marks`, `save_read_marks`) | present | - |  |
| First sight of a channel does not flag its whole past unread | srv:1858-1862, 1365-1368 (new channel) | — | present | built with this inventory: on a server with `read` (`first_sight`, ui.rs); without `read` see "Read positions kept locally" | |
| Unread dot per server, mention count per server and in total | srv:737-754, app:376 | ui.rs:342-363, 2698 | present | voice-channel text counts, notifies and has read marks where the server lists `voice_text` (`has_chat`); a channel that appears after `ready` starts as read (`settle_new_channel`). DMs count once per conversation, not per message |  |
| A blocked person's messages raise no mention, no notification, no ephemeral, no poke, no reaction notice | srv:1980, 2050, 2498, 3410 | ui.rs:2129 (notification, bell list), 2226 (ephemeral), 330 (poke) | present | the count too (`ui.rs`, `Frame::Message`); built with this inventory | |
| Blocked list and "who may write to me" kept by the server | srv:1133, 1783 | ui.rs:1171-1172, 1793-1796 | present | | |
| **Connection** | | | | | |
| Reconnect by itself: 1 s doubling to 30 s, ±25 % | retry.ts:19-26, srv:995-1003 | net.rs:1483-1491 | present | | |
| One attempt ends after 15 s | retry.ts:11, srv:882-887 | core `Options` time-outs (`Error::Timeout`), net.rs:1583 | present | | |
| After 8 failures in a row: status `error`, `core.conn.unreachable`, "Try again"; from then on tried every 5 min ±25 % (`slowRetry`), and once when the window is looked at (`lookAgain`) | retry.ts:5, srv:995-1001 | retry.rs:7 (`LIMIT` 8), net.rs:1713 (`retry_later`), 1735 (`gave_up`); ConnStatus::Unreachable ui/dialogs.rs:3676 with "Try again"; retry.rs (`slow`), net.rs (`look_again`) | present | - |  |
| Failures count starts over only after 30 s of being ready | srv:1745-1751 (`READY_STABLE_MS`) | net.rs:1798-1805 (`STAYED_UP`) | present | | |
| Words while retrying: `{name} cannot be reached. Trying again (attempt {tries} of {limit}).` + "Try now" | ConnState.svelte:55-57 | ui/dialogs.rs:3650-3672 (`sidebar.conn.offline` with name, tries and limit, + "Try now") | present | built with this inventory: `native.conn.offline` |  |
| After a lost connection: same offline screen with "Try now" | ConnState.svelte:55 | ui/dialogs.rs:3647-3672 (`ConnStatus::Offline` has "Try now" and the count); `Reconnecting` shows "Connecting to {name}" | present | - |  |
| Back on the network (`online` event): servers given up on are tried again | app:204-207 | net.rs:1713 (waits only; nothing listens for the network) | present | `online.rs`: a route out that comes back (looked at every 2 s) tries again the servers given up on for not being reached (net.rs) |  |
| "Connecting to {name}" | ConnState.svelte:60-62 | ui/dialogs.rs:2970 | present | | |
| "Add a server to begin" + button | ConnState.svelte:31-33 | ui/dialogs.rs:2954-2962 | present | | |
| "Remove from list" offered on every state but ready | ConnState.svelte:63-68 | ui/dialogs.rs:3624 (`remove`, on every state but online; also the rail menu ui/sidebar.rs) | present | - |  |
| Messages still pending when the connection drops are marked failed (`core.conn.lostMessage`) and wait, with their conversation, to be sent again; one that got through is found out by its id | server.svelte.ts (`failPending`, `unsent`, `askForUnsent`, `gotThrough`) | ui/unsent.rs (at the next `Online`, not at the drop) | present | | |
| Message not confirmed in 15 s is marked failed | srv:2308-2314 (`core.conn.noResponse`) | ui.rs:2158-2162 (`core.msg.sendingFailed`) | present | Other words | |
| Sending while not connected: `core.conn.notConnected` | srv:2305 | net.rs:2261, 2596, 2717 (`core.conn.notConnected`) | present | - | S |
| **Error and notice words** | | | | | |
| Server proof failed: `core.conn.serverProof` | srv:1701-1703 | net.rs:5214 (`why_failed` → `core.conn.serverProof`) | present | - |  |
| Protocol version: `core.conn.protocolVersion` (server v, client v) | srv:1695-1697 | net.rs:5215-5221 (`core.conn.protocolVersion` with the server's and this client's version) | present | - |  |
| Server key changed: `core.conn.identityChanged` + "Trust the new identity" (danger) | srv:1705-1712, 930-935; ConnState.svelte:51-52 | net.rs:1605-1608, 1835-1843 (`trust`), ui/dialogs.rs:3043-3067 | present | Native also offers "Try again" beside it | |
| Server names another id after the proof: `core.conn.identityMismatch`, connection ended | srv:1731-1736 | core/session.rs (the first `ready`: connection ends with `core.conn.identityMismatch`; a later `server` frame of another id: `Event::Forged`, then the connection ends with `Closed::Remote`) | present | As A3 `server`: tried by `a_server_that_names_another_id_later_is_hung_up_on` in `core/tests/hostile.rs` | |
| Bad address / plain HTTP refused: `core.conn.badAddress`, `core.conn.httpsOnly`, `core.conn.httpsOnlyApp`, `core.add.httpsOnly(App)` | srv:867-877, app:680-681, address.ts:54-72 | core/address.rs:97 (`Address::parse` refuses plain HTTP outside the own network, `private_host` :40), 109 (`plain_http_refused`), store.rs:450, ui/dialogs.rs:530 (`core.add.httpsOnlyApp`), net.rs:5213 (`core.conn.badAddress`) | present | - |  |
| Login refused: the server's message, else `core.conn.rejectedLogin` | srv:1100-1102 | net.rs:5229-5237 (`why_failed`, `removed_why`: the server's words, else `core.conn.rejectedLogin`) | present | - |  |
| Invite only / invite invalid | srv:1085-1092; ConnState.svelte:34-47 | net.rs:1868 (`NeedsInvite { invalid }`); ui/dialogs.rs:3690-3705 (`core.conn.inviteInvalid` / `sidebar.conn.inviteOnly`) | present | - |  |
| `rate_limited` at login: quiet, tried again | srv:1093-1094 | net.rs:1579-1580 | present | | |
| Claim link tried once | srv:1095-1100 | net.rs:1596-1597 | present | | |
| Kicked / banned: stays on the error screen with the server's words | srv:1462-1465 | net.rs:2050, 2112 (stays on the error screen with the server's words, no retry) | present | - |  |
| My timeout: `timedOutUntil` (composer and invite gating) | srv:708-710 | ui.rs:309-314 | present | Shown in the chat slice | |
| Other server errors: toast with the message, else the code | srv:1498 | ui.rs:1889 (6 s, ui.rs:2178) | present | | |
| Words of an error are cut (500 chars web, 300 bytes native) | frames.ts:476 | core/session.rs:1090-1106 | present | | |
| "This part could not be shown" boundary with "Try again" | App.svelte:62-67, 83-110 | — | n/a | | |
| **Servers** | | | | | |
| Saved list of servers with last known names (`schatter.servers`) | app:19, 161-168, 567-570 | store.rs:483-557 (`server.json`), net.rs:1336 | present | | |
| The page's own origin is always first in the list | app:164-167 | — | n/a | | |
| Add by URL, bare host or invite link; go to it; an existing one gets the invite | app:677-695, address.ts:75-100 | native/src/ui/dialogs.rs (`parse_address`, `percent_decoded`) | present | codes percent-decoded; built with this inventory | |
| "That does not look like a server address" (`core.add.notAddress`) | app:679 | ui/dialogs.rs:460 | present | | |
| Remove from list, with confirmation; forgets the pin, read marks, inbox, noticed version | app:698-729, srv:3102-3112 | ui/sidebar.rs:889-893, ui.rs:2118-2128, net.rs:1854-1865, store.rs:557 | present | `prefs.noticed[server]` dropped in `remove_server`; built with this inventory | |
| Leave a server (not the owner, needs `act`), then removed | srv:3487-3494, 1296; app:139 | ui/sidebar.rs:870-873, ui/dialogs.rs:523, ui.rs:1808-1814 | present | | |
| Reorder servers | not on the web either | — | n/a | | |
| Active server remembered (`schatter.active`) | app:20, 181-186, 579 | store.rs:581-596, ui.rs:1071 | present | | |
| Last channel per server | in memory only (srv:466-468) | in memory only (`Server::selected`) | present | Neither keeps it between runs | |
| Leaving a DM view goes back to the last text channel (`lastText`) | app:593-603 | ui/inbox.rs:88 (`last_text`), ui/chat.rs:667 | present | - |  |
| DM view over all servers (`dmView`, `openDms`, `lastDm`, `dmMentions`, `dmUnread`) | app:81, 612-643; App.svelte:19-28 | ui/inbox.rs:113 (`open_dms`), 405 (`dm_pick`), `dm_mentions` ui.rs:2113 | present | - |  |
| Server icon, cached name while offline | srv:628-630, 799 | ui.rs:256-262 | present | | |
| At most so many servers | none | net.rs:1639 (English literal) | n/a |  |  |
| **Links and start parameters** | | | | | |
| `#invite=CODE` / `#claim=TOKEN` in the page's address at load (taken, then removed from the address) | app:170-186, address.ts:102-119 | `--address`, `--invite`, `--claim` (main.rs args), ui.rs:977-994 | present | No `schatter://` link or file association on either side | |
| Invite field accepts a code or a whole link | ConnState.svelte:13-19 (`extractInviteCode`) | ui.rs:2499-2512 (`split_code`), ui/dialogs.rs:483-497 | present | | |
| Invite link shape `{base}/#invite=CODE` | srv:3496-3498 | invite dialog | present | Dialog slice | |
| `#specimen` page (dev build only) | main.ts:14-16 | — | n/a | | |
| **Drop, paste, copy** | | | | | |
| Files dropped on the chat are attached | components/Chat.svelte:1018-1019, 576-580 | ui/chat.rs:2455 (`on_drop_files`) | present |  |  |
| Files pasted into the composer are attached | Chat.svelte:570-574, 1051 | ui/chat.rs:2242 (`pasted`: files on the clipboard, or a picture alone, are attached; `keep_pasted` ui/chat.rs:471) | present | - |  |
| Files dropped on the file browser | components/FileBrowser.svelte:277 | ui/dialogs.rs:3484 (`on_drop_files` on the file list, into the open folder where one may upload; `files_dropped`) | present | - |  |
| A copied selection over more than one message reads `Name (time): text`, in one the text alone | copy.ts:46-50, 83-92 | ui/chat.rs:2408 (`selection_group`: one selection over the messages) | present | `ui/copy.rs` is `copy.ts` over what Rune says is selected; nothing could be selected until a press on text to select stopped the line to write in from taking the keys back, which cleared the selection it began (`parts::keeps_selection`); `e2e.rs` drags across a message, copies it and pastes it; where the desktop draws no menu of its own (Windows, Linux) a right click on what is selected offers Copy text and Select all, as a browser's does (`chat::MessageMenu`, `parts::selection_with_menu` for the topic and a card's name), and `e2e.rs` copies a part of a message so |  |
| **Persistence between runs** | | | | | |
| Identity (`schatter.identity`) | identity.ts:9, 41-78 | store.rs (`identity.json`, the web's export format, sealed with the keyring where there is one: `store/seal.rs`) | present | | |
| Unreadable identity is kept aside and the person told (`core.identity.setAside*`) | identity.ts:57-70, app:215-223 | store.rs:561 (`identity`: an unreadable file is an error, never overwritten), main.rs:178, fault.rs (a window says why) | present | - |  |
| Server key pins (`schatter.pins`), set after the first successful login | srv:369, 1757-1762 | store.rs:472-520 (64 kept) | present | | |
| Settings (`schatter.settings`) | settings.svelte.ts:6, 165-206 | store.rs:98-175 (`Prefs`), ui/settings.rs:1503 (`notify_reactions`), 1539 (`attention`), 1901 (`less_motion`), 677 (voice mode open), ui/inbox.rs:233 (`dms_folded`, `archive_folded`) | present | - |  |
| Own picture kept for servers joined later (`schatter.avatar`) | app:21, 742, 757-770, 114 | store.rs:688-706, net.rs:1556-1568 | present | | |
| Picture prepared for the strictest connected server | app:759-766 | ui/settings.rs:242-256 (the least of the connected servers' limits) | present | - |  |
| Card picture (`schatter.card`) and `syncCard` | app:22, 776-830 | store.rs (`card`, `save_card`, `forget_card`: an empty file is "none"), net.rs:1377 (`card_owed`), 2362 (`Cmd::MakeCard`) | present | kept as the web keeps it (undecided, a picture, none); another identity forgets it; test `net::tests::the_picture_behind_the_card_is_made_sent_and_taken_to_a_server_that_was_away` | |
| Read marks (`schatter.read.*`) | above | store.rs:829 (`read_marks`), 837 (`save_read_marks`), 867 (`forget_read_marks`) | present | - |  |
| Own messages remembered for reaction notices (`schatter.mine.*`) | srv:329, 2003-2045 | inbox.rs (`note_mine`), store.rs:803 (`inbox.json`) | present | - |  |
| Inbox (`schatter.inbox`) | inbox.svelte.ts:4 | inbox.rs, store.rs:803-821, ui/inbox.rs | present | - |  |
| Local DM archive moved to the server once (`schatter.archived.*`) | srv:1888-1898 | migrate.rs (`archived_lists`), store.rs (`save_old_archive`, `take_old_archive`, `archived.json`), ui.rs (`move_archive`, on `ready`) | present | Taken over from the desktop app's storage on the first start, kept by the server's key or address, and put away once with `dm_archive` on the first `ready` of a server with `archive`: not what is unread, not what is put away already; tests `migrate::tests::conversations_put_away_in_the_page_are_read`, `ui::tests::conversations_put_away_in_a_browser_are_put_away_once` | |
| Member list folded (`membersFolded`, old key `schatter.members`) | app:646-654, settings.svelte.ts:8, 170 | store.rs:151 (`members_open`) | present | | |
| Guests list open (`schatter.guestsOpen`) | components/Members.svelte:35-47 | ui/members.rs:175-198, store.rs:163 (`guests_open`) | present | - |  |
| Recent emoji (`schatter.emoji`) | emoji picker | store.rs:153 | present | | |
| Noticed app version per server (`desktopNoticed`) | app:298-301 | store.rs:121, ui.rs:3032-3038 | present | | |
| Drafts per channel | in memory (Chat.svelte:13) | in memory (ui/chat.rs:364-386) | present | Neither keeps them between runs | |
| Typing indicators | none on the web | none | n/a | | |
| **Features of older servers** | | | | | |
| `has(feature)`; `reply`, `mention`, `files` only together with `msg2` | srv:845-849 | native/src/ui.rs (`has_feature`, used by `Server::has`) | present | built with this inventory | |
| `act` missing → legacy frames; "Leave" hidden | srv:3198-3202, 3488 | ui/sidebar.rs:1129 only | present | unsigned legacy frames through `act_unsigned` (core) |  |
| `mod` missing → no moderation, deleting only as before, invites only for admins | srv:697-705, 721 | ui.rs:305-307, ui/chat.rs:486; `can_invite` ui.rs:316-321 ignores `mod` | present | built with this inventory | |
| `acl` | srv:723, Sidebar.svelte:239, 390, 460 | ui/chat.rs:479, 1021; ui/sidebar.rs:165, 781 | present | | |
| `read` | srv:1860, 3122 | ui/chat.rs:882, ui.rs:545-562, readmarks.rs | present | - |  |
| `presence` | srv:3184, 3189 | ui/members.rs:208, ui.rs:2189 | present | | |
| `avatar` | srv:3153 | net.rs:1556, 1907 | present | | |
| `react`, `edit`, `reply`, `mention`, `eph`, `files`, `sound`, `poke`, `dm`, `table`, `table_switch` | Chat / Sidebar / PersonCard / GameMenu | ui/chat.rs:482-484, 852-868, 1907; ui/sidebar.rs:166, 591, 754; ui/members.rs:238-239; ui/game.rs:51-430 | present | | |
| `voice_text`, `archive`, `card`, `cases`, `cases_switch`, `case_craft`, `regular` | srv:674, 1869, 1579, 1552, 1557, 857 | ui.rs:546 (`voice_text`), ui/inbox.rs:285 (`archive`), ui/cases.rs:586, 764, 908 (`cases`, `cases_switch`, `card`), ui/members.rs:62 (`regular`) | present | - |  |
| `codecs` | voice:971, 1538 | net.rs (`share_codec`, `screen_codecs`), core voice.rs (`first_video`, `ScreenReady::first`) | present | with `codecs` a share starts in H.264 and follows `screen_codecs`, as the web client's choice put first in the offer; without it, in the first codec of the server's offer that this client sends (VP8 there), as a browser sends where the web client leaves the order to it. Only constrained baseline is sent, so there is no ranking of H.264 profiles to do; tests `a_share_starts_in_the_offers_first_codec_where_the_server_ranks_none`, core `the_first_codec_of_a_screen_line_is_one_that_can_be_sent` |  |
| Limits the server states (`limits.*`) with fallbacks for older servers | proto:604-617 (`limitOf`), srv:804, 1571 | core/wire.rs:513-570, net.rs:1634 | present | | |
| Games switched off while at a table / a game: said and ended | app:123-133 | net.rs:1637-1650 | present | `games.ended.off` and the other `games.ended.*` (net.rs `games_off`, `table_gone`) |  |
| **Versions and updates** | | | | | |
| "A new version of this page is ready" + Reload / Later | app:226-246, App.svelte:155-161 | — | n/a | Browser only | |
| Desktop app: a connected HTTPS server offers a newer version → notice, link, Dismiss (remembered per server) | app:252-270, 298-301; App.svelte:138-153; proto:72-107 | offer.rs, ui.rs:4206-4320 | present |  |  |
| Desktop app: Update → loading with per cent → "Restart" / "Later" / failed | app:278-296, 346-348; App.svelte:119-137 | ui.rs:4395-4490 (`load_update`, `update_progress`, install), ui/settings.rs:1977 (`update_section`), update.rs | present | Replaces itself only for an AppImage or the Windows installer; other builds keep the link to the browser |  |
| Browser: offer of the server's desktop package (`homeOffer`) | app:303-308 | — | n/a | | |
| Changelog | lib/changelog.ts, components/Changelog.svelte (settings) | changelog.rs, ui/settings.rs:2086-2161 (`notes_view`), ui.rs:1037 (the notes open after an update) | present | On purpose other than the web: the newest release is marked "Included in this build" (accent's soft ground), since this program counts versions of its own; versions and group titles in medium weight |  |
| **Onboarding and identity** | | | | | |
| First run: ask for a name; nothing connects before there is one | App.svelte:71-72, components/Welcome.svelte, app:213, 369-373, 849-860 | ui.rs (`started`, `welcome_view`), names.rs, net.rs (`refused_nameless`, `Cmd::SetName`) | present | `core.name.*` checks in the welcome field and the least any server allows. Native connects to saved / given servers at once, also without a name; a server that refused for want of one (`Conn::refused_nameless`) is tried again by the first name entered (tried by `the_first_name_tries_again_the_servers_that_refused_without_one`) | |
| Identity made on first start | identity.ts:26-30, 76-78 | store.rs:416-420 | present | | |
| Rename everywhere | app:849-860 | ui/settings.rs:226, 462, names.rs; net.rs:2187 | present | - |  |
| Import identity: every server reconnected, voice left, name kept if the file has none | app:1064-1089, identity.ts:89-104 | ui/settings.rs:345, net.rs:2203 (`Cmd::SetIdentity`) | present | the old identity's picture is dropped (net.rs, `SetIdentity`: another key is another person) |  |
| Export identity | identity.ts:84-87 | ui/settings.rs:213-237 | present | | |
| Migration from the Electron app | — | migrate.rs, main.rs:173 (`first_start`), ui.rs:1325 | present | identity, servers, settings, picture, and the soundboard sounds (`idb.rs` reads Chromium's IndexedDB; what does not read is counted and said); an identity the desktop app sealed is named and moves as a file |  |
| **Layout and look** | | | | | |
| Member list folds away and stays so | app:646-654; App.svelte:78 | `prefs.members_open`, ui.rs:2610-2621 | present | | |
| Narrow window: navigation and members as drawers with a veil | App.svelte:113-115, 231-280; app:75 | window is at least 720 wide (main.rs `min_size`) | n/a | | |
| Theme and accent follow the settings and the system | App.svelte:38-42 | ui.rs:1106-1127, 2645-2661 | present | | |
| Less motion from the settings | App.svelte:45-47 | ui/settings.rs:1901 (switch), ui.rs:1104, 3599 | present | - |  |
| Update / notice bar at the top | App.svelte:119-161 | ui.rs:2972 (above the chat) | present | On purpose: a newer version on offer floats at the top as the web's `.update` card, with a plain button (any server may offer a program), naming the server by its name and host (`ui.rs` `offer_view`, `offer_from`); the update loading and the other notices stay a bar | |
| Pokes shown as cards (4 at once) | srv:360, 3414; components/Pokes.svelte | ui/members.rs:628 | present | Drawn under dialogs and the picture viewer, with the offer of a newer version above them (`ui.rs` `top_floats`); Each is said as it comes (`role=alert`, labelled by its title) | |
| "Pick a conversation" / "No conversations" in the DM view | App.svelte:97-98 | ui/inbox.rs:405 (`dm_pick`) | present | - |  |
| News of new cases | app:657-669 | ui/cases.rs:1022 (`case_news`) | present | - |  |
| **Games (app level)** | | | | | |
| Hot-seat game in the window | app:889-919 | ui/game.rs (`toggle_game`, Ctrl+Shift+P) | present | | |
| Invite to a table, join, wait for seats, start when full, watch | app:922-1032 | ui/game.rs:216-248, net.rs:1666-1680 | present | | |
| Table ends when the connection is lost / server removed / tables switched off / table closed | app:118-133, 714, 979-985 | net.rs:1793, 1855, 1637-1650, 1673 | present | `games.ended.lost/removed/off/closed` (net.rs `table_gone`) |  |
| Invitation message text `games.invitationText` | app:938-942 | ui/game.rs:221 (`Cmd::Invite`) | present | Not compared word for word | |
| **Bounds on what a server can make the client keep** | | | | | |
| Frame size, members, channels, DMs, former names, log length, logs kept, reactions, pokes, tables, ephemeral bytes | srv:153-167, 342-394 | core/session.rs, core/state.rs, ui.rs (`MAX_*`, `EPH_*`) | present | The web's numbers are stated to be the core's (srv:331-334) | |

## Inventory: chat slice (Svelte client vs native client)

Verified in code on branch `claude/native-inventory`; nothing taken from `native/RELEASE.md` or READMEs.
Paths: Electron side is under `client/src/` (`components/…`, `lib/…`), native side under `native/src/` (`ui/chat.rs` is written `chat.rs`, `ui/rich.rs` `rich.rs`, `ui/markup.rs` `markup.rs`, `ui/emoji.rs` `emoji.rs`, `ui/dialogs.rs` `dialogs.rs`, `ui/time.rs` `time.rs`, `ui/parts.rs` `parts.rs`, `ui/members.rs` `members.rs`; `ui.rs`, `net.rs`, `fetch.rs` are in `native/src/`).
Status: **present**, **partial**, **absent**, **in work** (another session is building it; the current state is still described).
Size: S (under ~50 lines, certain), M, L. `-` where nothing is to do.

Not in the Svelte slice at all (so no rows): typing indicators, an unread divider, pins, message search, threads, per-message context menus (the Svelte chat has only the hover toolbar and the browser's own menu; native has one as an extra: a right click, the Menu key or Shift+F10 on a message offers Copy text (what is selected, else what the message says) and Select all, then Reply, Add reaction, Edit and Delete as its toolbar allows, Open link and Copy link on a link, Open picture and Save picture on a picture: `chat::MessageMenu`, which `e2e.rs` opens and copies with), sounds played by the chat view. The read marker (`read` frame) is sent from `lib/server.svelte.ts`, outside this slice; native sends it from `chat.rs:405-446`.

### Chat.svelte: header

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Title with `#` (channel) or `@` (DM) glyph and name | Chat.svelte:708-713 | chat.rs:1415-1437 | present | native: a direct message is titled "@ Olivia · Harbour": the server that carries it, which the list of all of them mixes | - |
| Voice channel title with speaker glyph; the written chat of a voice channel (`VoiceStage` above, edge text `chat.startVoice`) | Chat.svelte:709-710, 731, 746 | native/src/ui/chat.rs:2339-2343 (speaker glyph), 1071-1081 (`chat.startVoice`), 2439-2441 + native/src/ui/screens.rs:615 (`voice_stage`); the composer follows `can` of the channel (2306) | present | - | - |
| Topic after the title, selectable for copying | Chat.svelte:714 | native/src/ui/chat.rs:2354-2362 (`selectable(true)`, cut to 200) | present | - | - |
| Navigation drawer button (`chat.nav.open`), only at widths ≤ 760 px | Chat.svelte:705-707, 1545-1548 | native/src/ui/chat.rs:2323-2330 (`NARROW_NAV`, `set_drawer` native/src/ui/chat.rs:290) | present | - | - |
| Notifications bell (`Inbox`) | Chat.svelte:716 | native/src/ui/chat.rs:2364; native/src/ui/inbox.rs:563-605 (`chat.inbox.open`, unread count) | present | - | - |
| Games menu button (not in voice channels) | Chat.svelte:717 | chat.rs:1383, 1445 | present | (other slice) | - |
| A guest is not offered games, attaching, sharing, inviting or new conversations; the lobby's chat opens by itself, its voice does not | Chat.svelte:479, 811; Sidebar.svelte:199, 591; GameMenu.svelte:136 | chat.rs (`may_attach`, `chat`), game.rs, sidebar.rs (`voice_panel`), members.rs (`shared`: `may_reach`), inbox.rs; ui.rs (`after_ready`, `can_invite`) | present | tried in `tests/look.rs` | - |
| Members toggle (`chat.members.toggle`, tooltip `chat.members`), hidden in DMs | Chat.svelte:718-728 | native/src/ui/chat.rs:2365-2386 (only where `dm_peer` is none; narrow window opens a panel) | present | - | - |
| "Encrypted" / "Not encrypted" in the head of a conversation, with the reason as tooltip; a press opens the other one's card, which has the key | Chat.svelte (`dm-seal`) | native/src/ui/chat.rs (`chat-dm-seal`) | present | - | - |
| Whom nothing is written to in the clear any more (`schatter.sealed.<server id>`, and the conversations: `schatter.sealed-talks.<server id>`) | dm.ts (`Pins`); server.svelte.ts | native/src/store.rs (`pins`, `sealed-dms`); core/src/dm.rs (`Pins`) | present | One file for all servers | - |
| Watched screens and a game panel above the messages | Chat.svelte:732-738 | chat.rs:1481-1482, 1500-1501 | present | (other slices) | - |

### Chat.svelte: message list

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| List announced as a log, `chat.log` ("Messages in {label}") | Chat.svelte:740 | native/src/ui/chat.rs:2389-2392 (`role("log")`, `chat.log`) | present | - | - |
| Start of channel: `chat.start` | Chat.svelte:746 | chat.rs:497-505 | present | | - |
| Start of DM: `chat.dm.sealed`, or `chat.dm.notice` with the reason (`chat.sealed.offWhy`, `chat.sealed.offServer`) | Chat.svelte (`dm-notice`) | native/src/ui/chat.rs (`make_rows`, `Row::Edge`); native/src/ui.rs (`clear_why`) | present | The web's second sentence, that a browser gets its page from the server (`chat.dm.sealedBrowser`), is a browser's alone: this program does not come from there. In the desktop app the web client does not say it either | - |
| Message that came in the clear into an encrypted conversation: `chat.sealed.clear` with tooltip | Chat.svelte (`in-the-clear`) | native/src/ui/chat.rs (`MsgRow::beside`) | present | Where "(edited)" stands, before it | - |
| Message that does not open: `chat.sealed.shut`, also as a quote, in a notification and behind the bell | Chat.svelte (`sealed-shut`); server.svelte.ts (`wordsOf`) | native/src/ui/chat.rs (`shut_line`, the quote in `make_rows`); native/src/ui.rs; native/src/ui/inbox.rs (`words_of`) | present | - | - |
| Loading mark while a page is fetched (`chat.loading`) | Chat.svelte:748-749 | chat.rs:1538-1543, 1560-1564 (the word "Loading" in the Older/Newer row) | present | Text, not the breathing dot | - |
| Day separators: Today / Yesterday / written-out date with weekday | Chat.svelte:64-68, 756-758; util.ts:168, 320-326 | native/src/ui/chat.rs:1146-1148; native/src/ui/time.rs:127-152 (`date_with_weekday`, `day`) | present | - | - |
| Grouping: new head on new day, other author, > 5 min gap, or after an ephemeral message | Chat.svelte:43, 64-68 | chat.rs:187, 257-259, 546, 550-555 | present | On purpose: a reply starts a group of its own (`chat.rs` `starts_group`), so that who replied is always named; the web's shows no name on a reply inside a group | - |
| Avatar in the gutter of a head row | Chat.svelte:776-778 | chat.rs:2643-2654 | present | | - |
| Click on avatar opens the person's card | Chat.svelte:776 (`use:person`) | native/src/ui/chat.rs:3868-3895 (`chat-face-`, press opens `card_from_chat` native/src/ui/chat.rs:2562; right click `menu_from_chat` 2577) | present | - | - |
| Author name; click opens the person's card (underline on hover) | Chat.svelte:784, 1387-1399 | native/src/ui/chat.rs:3929-3948 (`chat-author-`, press = card, right click = person menu) | present | - | - |
| Namesake tag: start of key beside the name, tooltip `people.sameName` | Chat.svelte:785-787; server.svelte.ts:836 | native/src/ui/chat.rs:3787-3794 (`name_tag`, `people.sameName`), 1240 (shared names), 3949 | present | - | - |
| Time beside the name, tooltip with full date and time | Chat.svelte:788; util.ts:167-172, 313 | chat.rs:643-644, 2695-2701; time.rs:20-36, 81-83 | present | Full form has no seconds | - |
| Full date/time tooltip on the text of follow-on rows | Chat.svelte:805 | chat.rs:2655-2663 (clock shown in the gutter on hover, no date) | present | built with this inventory; On purpose: the gutter shows the clock without AM/PM (12 pixels, tabular digits), which would not fit its 36 pixels; the tooltip has the full time | |
| Reply quote line: "Name: text" (140 chars, marks stripped, spoilers masked) or files label | Chat.svelte:339-345, 791-796; markup.ts:271-283; files.ts:164-173 | chat.rs:579-614, 2665-2680; markup.rs:558-583; chat.rs:2578-2591 | present | On purpose: drawn under the name row, as the web's, lit in the second tone when pointed at; its blocks are joined by ` · ` (`markup.rs` `preview_of`), the web's by a space, which ran a quote into what follows | - |
| Click on quote jumps to the original (history `around`) | Chat.svelte:792 | chat.rs:2675-2678, 1127-1183 | present | | - |
| Quote of a deleted message: `chat.preview.deleted` | Chat.svelte:342 | chat.rs:602 | present | | - |
| Quote of a message whose signature fails: `chat.preview.unsigned` | Chat.svelte:343 | native/src/ui/chat.rs:1184 (`!o.verified` gives `chat.preview.unsigned`) | present | - | - |
| Quote not loaded yet: "…" and fetched (`messages_get`) | Chat.svelte:341 | chat.rs:603-608, 708-723 | present | | - |
| Message of a blocked person folded (`chat.blocked`), click shows it | Chat.svelte:797-801, 806 | chat.rs:668-669, 2704-2714 | present | | - |
| "(edited)" mark with tooltip `chat.editedAt` | Chat.svelte:809-811 | chat.rs:647-650, 2731-2737 | present | On purpose: after the time on a row with the name; on a row without one at the end of the last words (not copied; its time is in the tooltip of the time in the gutter, so that it is no stop of the keys); on a line of its own only after a code block or under files alone (`rich.rs` `edited_at`) | - |
| Long message (> 1200 chars or > 16 lines) clamped, `chat.showMore` / `chat.showLess` | Chat.svelte:285, 804, 813-817 | chat.rs:196-197, 241-253, 2947-2965 | present | Cut, not faded | - |
| Game invitation in a message | Chat.svelte:819 | chat.rs:675-679, 2727-2729 | present | (other slice) | - |
| Reaction chips: emoji and count, own ones pressed, click toggles (`react` frame) | Chat.svelte:820-836 | chat.rs:653-658, 2739-2757, 2893-2905 | present | | - |
| Reaction chips inert without `react` permission, when timed out or offline | Chat.svelte:289, 830 | chat.rs:481-482, 2753-2755 | present | | - |
| Reaction tooltip: who reacted (names, `chat.reactionMore`), `chat.reactionUnchecked` and dashed look until checked; `reactions_get` for the rows on screen | Chat.svelte:143-184, 825-826, 1267-1275 | native/src/ui/chat.rs (`reacted_by`, the chips: dashed and faint while `reactions_checked` is false), native/src/ui/reacted.rs (`checked`) | present | | |
| "Add reaction" chip at the end of the reactions | Chat.svelte:837-841 | chat.rs:2759-2767 | present | | - |
| Bad-signature flag `chat.signature.bad` with tooltip `chat.signature.badTitle` | Chat.svelte:844-848 | chat.rs:2771-2781 | present | | - |
| Hover toolbar: add reaction (permission `react`, feature `react`) | Chat.svelte:851-855 | chat.rs:2818-2826 | present | | - |
| Hover toolbar: reply (permission `send`, feature `reply`) | Chat.svelte:291-297, 856-860 | chat.rs:483, 2827-2840 | present | built with this inventory: what was being edited is put back as the draft | |
| Hover toolbar: edit own message (permission `send`, feature `edit`) | Chat.svelte:861-865 | chat.rs:484, 664, 2841-2849 | present | | - |
| Hover toolbar: delete (own, or `manage_messages`/rank), confirm dialog `chat.delete.title`, `chat.delete.own` / `chat.delete.other` with {name}, `delete` frame | Chat.svelte:675-685, 866-875; server.svelte.ts:720-728 | chat.rs:565-577, 2850-2877; dialogs.rs:511-521 | present | built with this inventory | |
| No toolbar on pending or failed messages | Chat.svelte:849 | chat.rs:664-667 | present | | - |
| Pending message dimmed | Chat.svelte:762, 1364-1366 | chat.rs:651, 2717-2719 | present | | - |
| Failed message: reason, `chat.sendAgain`, `chat.discard` | Chat.svelte:631-637, 878-884 | chat.rs:652, 2782-2811, 2915-2943; ui.rs:1305-1312 | present | | - |
| Row that pings me highlighted (accent bar) | Chat.svelte:767, 1179-1182 | chat.rs:661, 2632-2637; ui.rs:2478-2494 | present | | - |
| Message jumped to is centred and marked for 2.5 s | Chat.svelte:347-361, 1221-1223 | chat.rs:193-194, 685-691, 1486-1507, 2638-2640 | present | | - |
| View follows the newest message; stays in place when older ones are put before | Chat.svelte:363-397 | chat.rs:1462 (`stick_bottom`), 1469-1477 | present | | - |
| Follows the end when the list changes size (screen opens, window resized) | Chat.svelte:410-421 | chat.rs:1462 | present | | - |
| Older page fetched near the top (and until a short channel fills) | Chat.svelte:102, 395 | chat.rs:493-496, 1571-1578, 1588-1613 | present | | - |
| Newer page fetched near the bottom after a jump | Chat.svelte:103 | chat.rs:776-778, 1579-1583, 1615-1640 | present | | - |
| "You are looking at older messages. Jump to present" when a jump left newer ones unloaded | Chat.svelte:399-404, 908-912 | chat.rs:1670-1691, 1185-1203 | present | built with this inventory: drawn before the early returns | |
| The same line when merely scrolled up ≥ 64 px with everything loaded (scrolls to the end) | Chat.svelte:93-101, 405-407, 908 | native/src/ui/chat.rs:2425-2436 (`away` from `AWAY` = 64), 2693-2715 (the line, scrolls to the end) | present | - | - |
| Ephemeral messages stand among the others by server time | Chat.svelte:59-72, 753-755, 888-890 | chat.rs:530-548, 684 | present | | - |
| Copying a selection over several messages gives "Name (time): text" per message (`copy.ts`) | Chat.svelte:107-141; copy.ts:15-92 | native/src/ui/rich.rs:441-486 (`blocks`: `copy_prefix` "Name (time): "), native/src/ui/rich.rs:258; native/src/ui/chat.rs:2411 (`selection_group(true)` over all rows) | present | `ui/copy.rs` (`formatCopy`: one line a message, quotes with `> `, files alone as their name) | - |
| Row background on hover | Chat.svelte:1360-1362 | chat.rs:2631 | present | | - |

### Chat.svelte: composer and footer

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Placeholder `chat.composer.placeholder` ("Message #name") | Chat.svelte:1063 | chat.rs:1668, 1915 | present | | - |
| Placeholder in ephemeral mode: `chat.eph.placeholder` | Chat.svelte:1063-1064 | chat.rs:1668 (always the ordinary one; key unused) | present | built with this inventory | |
| Dashed outline of the composer in ephemeral mode | Chat.svelte:1015, 1481-1484 | native/src/ui/chat.rs:3037-3040 (`border_dash(4.0, 3.0)` when `self.eph`) | present | - | - |
| Line grows with the text (to 200 px / 8 lines), then scrolls | Chat.svelte:444-454 | chat.rs:1910-1945 | present | | - |
| Composer focused when a channel opens | Chat.svelte:439-442 | chat.rs:303, 309 | present | | - |
| Enter sends, Shift+Enter breaks the line | Chat.svelte:658-660 | chat.rs:1921-1925 | present | | - |
| Escape gives up an edit or a reply | Chat.svelte:661-664 | ui.rs:2815, 3042-3057 | present | | - |
| Arrow Up in an empty line edits one's last message | Chat.svelte:665-672 | chat.rs:1064-1079, 1930-1933 | present | | - |
| Mention list on `@…` (feature `mention`): up to 8 members, prefix first, online first, by name | Chat.svelte:204-233, 949-970 | chat.rs:973-1036, 1869-1899 | present | | - |
| `@everyone` / `@here` offered with `mention_everyone` (or moderator without `acl`), each with its hint (`chat.mention.all`, `chat.mention.here`) | Chat.svelte:217-222, 963-965 | native/src/ui/chat.rs:2941-2946 (`chat.mention.all`, `chat.mention.here`), 1633-1646 | present | - | - |
| Start of key shown beside every member in the list | Chat.svelte:961-962 | native/src/ui/chat.rs:2941-2948 (first 6 characters of the key, in mono, for everybody) | present | - | - |
| Mention list keys: Up/Down move, Enter/Tab take, Escape closes | Chat.svelte:640-656 | chat.rs:1921-1938, 1064-1086; ui.rs:2818-2820, 3043 | present | | - |
| Mention list: click takes, focus stays in the line | Chat.svelte:957-958 | chat.rs:1889-1896 | present | | - |
| List follows the caret (click, arrows, Home/End) and closes on blur | Chat.svelte:1052-1057 | native/src/ui/chat.rs:1598-1612 (`composer_changed`), 2996 (`on_input_selection`: asked again on caret moves); no close on blur | present | the list is asked again on a caret move, keeps the keys in the line and closes when the line loses them | - |
| Picked names sent as `<@key>`, `at` list; `all` / `here` only when picked from the list | Chat.svelte:249-264, 586, 619 | native/src/ui/chat.rs:1507-1516 (`picked_all` / `picked_here` only when taken from the list, offered only with the right), 1680-1690 | present | - | - |
| Draft kept per channel while the program runs | Chat.svelte:13, 423-437 | chat.rs:364-386 | present | | - |
| Edit mode: `chat.editing` bar with cancel; the draft comes back afterwards | Chat.svelte:299-317, 927-931 | chat.rs:1088-1124, 1742-1750 | present | | - |
| Edit saved (`edit` frame), mentions turned back into names for editing | Chat.svelte:266-273, 609-612 | chat.rs:790-813, 1101-1112; net.rs:1943-1956 | present | | - |
| An edit the server refuses comes back into the composer with what was typed | Chat.svelte:326-337; server.svelte.ts:1478 | native/src/ui/chat.rs:1772-1796 (`edit_refused`: the line comes back with what was typed); net.rs sends it | present | - | - |
| Reply bar `chat.replying` with `chat.notify` checkbox (feature `mention`, not for oneself) and cancel | Chat.svelte:932-939 | chat.rs:1751-1783 | present | | - |
| Reply pings the author unless unticked | Chat.svelte:616 | chat.rs:851-866 | present | | - |
| Notice line for errors, gone after 5 s | Chat.svelte:696-701, 941-943 | chat.rs:1692-1699; ui.rs:2174-2181 (6 s) | present | built with this inventory: also shown where one may only read; without an open channel see the sidebar table | |
| Timed out: `chat.timedOut` with the time, composer hidden | Chat.svelte:687-694, 944-948, 1016 | chat.rs:1409, 1658-1663 | present | | - |
| Read only: `chat.readOnly`, composer hidden (permission `send`) | Chat.svelte:971-973, 1016 | chat.rs:1397, 1664-1666 | present | | - |
| `chat.message.tooLong` when over the limit | Chat.svelte:587-590 | chat.rs:843-846, 2265-2268 | present | | - |
| Length limit from the server (`limits.content`) on the field, and a counter of what is left below 400 | Chat.svelte:279, 1062, 1067-1069 | native/src/ui/chat.rs:456-459 (`chars_left`), 3062-3090 (`chat-left`), `content_limit()` on `parts::cap` 2990 | present | - | - |
| Send button once there is text or a file; disabled with tooltip `chat.waitingFiles` during uploads | Chat.svelte:485, 1070-1081 | chat.rs:829-838, 1998-2004 | present | Says `chat.waitingFiles` as a notice on send instead of disabling | - |
| Attach button (`chat.attach`): permission `attach`, feature `files`, upload limit, not in DMs, not while editing; several files | Chat.svelte:480-484, 1021-1036 | chat.rs:1398-1408, 1365-1374, 1966-1972 | present | | - |
| Files dropped onto the composer | Chat.svelte:576-580, 1018-1019 | chat.rs:1494-1498 (anywhere on the chat) | present | | - |
| Files pasted from the clipboard into the composer | Chat.svelte:570-574, 1051 | native/src/ui/chat.rs:2242 (`pasted`), 2998 (`on_input_paste`), 471-500 (`keep_pasted`) | present | - | - |
| `chat.filesMost` at the files-per-message limit | Chat.svelte:531-534 | chat.rs:1215-1228, 895-902 | present | | - |
| Empty file refused with `chat.file.empty` | Chat.svelte:535-538 | native/src/ui/chat.rs:2068-2072, 3334 (`chat.file.empty` as a notice, no chip) | present | - | - |
| Too large refused with `chat.file.tooLarge` ({name}, {size}) | Chat.svelte:539-542 | native/src/ui/chat.rs:2073-2080, 2264 (`chat.file.tooLarge` with name and size) | present | - | - |
| How long the files of a message are kept (feature `files_ttl`): For good, 1 hour, 1 day, 1 week, asked anew for each message; `meta.ttl`; "Available until …" under them, "File expired" after | Chat.svelte (`files-keep`), Attachments.svelte (`files-until`) | native/src/ui/chat.rs (`KEEPS`, `chat-keep`), native/src/ui/rich.rs (`files`) | present | - | - |
| Same bytes attached twice: dropped with `chat.file.duplicate` | Chat.svelte:553-557 | native/src/ui/chat.rs:2015-2030 (`chat_duplicate`), native/src/ui.rs:1792-1797 (`chat.file.duplicate`), native/src/ui/chat.rs:3343 (ephemeral) | present | - | - |
| Upload chip: name, progress, size when done, error | Chat.svelte:993-1004 | chat.rs:1790-1799, 1831-1851 | present | Percent and "✓" for bar and size | - |
| Chip: spoiler checkbox (`chat.spoiler`) | Chat.svelte:1005 | chat.rs:1852-1857 | present | | - |
| Chip: remove (`chat.file.remove`), stops the upload | Chat.svelte:565-568, 1006-1008 | chat.rs:1858-1863 | present | | - |
| Pictures lose their location data; thumbnail of 480 px / 64 kB | files.ts:6-113, 243-270 | fetch.rs:368-430, 496-; chat.rs:1251 (`prefs.strip_location`) | present | | - |
| Files waiting are dropped when the channel is left | Chat.svelte:496-504 | chat.rs:1831-1835 (kept per channel) | present | Differs: they wait in their channel | - |
| Ephemeral toggle (`chat.eph.toggle`; feature `eph`, not while editing) | Chat.svelte:479, 1037-1049 | chat.rs:1907, 1973-1988; also Ctrl+E, ui.rs:2836-2847 | present | | - |
| Toggling ephemeral stops and drops ordinary uploads | Chat.svelte:487-494 | native/src/ui/chat.rs:796-811 (`toggle_eph` cancels and drops ordinary uploads) | present | - | - |
| Ephemeral bar: `chat.eph.mode` / `chat.eph.modeDm` / `chat.eph.modeSealed` | Chat.svelte:913-916 | chat.rs:1701-1714 | present | | - |
| "Shown for" select: 1 min, 10 min (default), 1 h, 1 day | Chat.svelte:471-477, 917-924 | native/src/ui/chat.rs:2767, 2845-2860 (`select`, `select_list` of `EPH_TTLS`) | present | - | - |
| Cancel ephemeral mode | Chat.svelte:925 | chat.rs:1732-1740 | present | | - |
| Ephemeral file chips: name, size, spoiler, remove | Chat.svelte:974-992 | chat.rs:1801-1829 | present | | - |
| Ephemeral files: count limit, empty file, `chat.eph.tooLarge` for the sum | Chat.svelte:506-524 | chat.rs:2214-2256 | present | | - |
| Ephemeral attach allowed by `limits.eph_files` and `attach` (always in DMs) | Chat.svelte:481-482 | chat.rs:1398-1401 | present | | - |
| Photos in ephemeral messages lose their location data; size, hash and duplicates go by what is left | server.svelte.ts (`sendEphemeral`) | net.rs (`ephemeral`), ui/chat.rs (`submit_eph`: `prefs.strip_location`) | present | | - |
| Ephemeral send (`eph` frames with ttl, no pings) | Chat.svelte:592-608 | chat.rs:2260-2318 | present | | - |
| Ephemeral refused: text and files come back into the composer, with a notice | Chat.svelte:594-602 | native/src/ui/chat.rs:1905-1926 (`eph_refused`: text and picks come back, only where typed) | present | - | - |
| Ephemeral text is never kept as a draft | Chat.svelte:432 | chat.rs:364-368, 355-360 | present | | - |
| Reply or edit leaves ephemeral mode | Chat.svelte:293, 300 | chat.rs:2836, 1116 | present | | - |
| Writing while looking at an old page goes back to the present | Chat.svelte:614-615 | chat.rs:917-920 | present | | - |
| `chat.message.notSent` when sending throws | Chat.svelte:618-623, 601 | ui.rs:1305-1312, 2160 (`core.msg.sendingFailed` on the row) | present | Said on the failed row | - |
| Emoji picker opened from toolbar or "+" chip; the same button closes it | Chat.svelte:320-324, 894-905 | chat.rs:2907-2913; dialogs.rs:1220-1247 | present | | - |

### Rich.svelte and lib/markup.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| `**bold**`, `*italic*`, `` `code` ``, nesting to depth 8, at most 100 pieces | markup.ts:23-28, 150-224 | markup.rs:46-48, 345-; rich.rs:168-177 | present | | - |
| Code block between ``` lines (language name not shown) | markup.ts:233-269; Rich.svelte:50-54 | markup.rs:488-; rich.rs:396-413 | present | | - |
| Code block "Copy" button on hover | Rich.svelte:20-22, 53 | rich.rs:414-431 | present | its label turns to "Copied" (kept with the message's state, until another of its blocks is copied); reached with Tab, which shows it | |
| Long code lines scroll sideways | Rich.svelte:89-101 | native/src/ui/rich.rs:473-486 (`scroll_x`, no wrap) | present | - | - |
| Quote lines `> ` | markup.ts:262-266; Rich.svelte:55-56, 69-74 | rich.rs:386-395 | present | | - |
| Bare http(s) addresses become links (word start, trailing punctuation off, taken whole) | markup.ts:49-125 | markup.rs:76-190 | present | | - |
| Link opens outside the app | Rich.svelte:25-29 | rich.rs:205-211, 240-244; markup.rs:245-268 | present | Native also shows the address that will be opened as the link's tooltip (`markup::target`) | - |
| Link drawn left-to-right and isolated; non-ASCII host shown as `xn--…` | Rich.svelte:27; markup.ts:132-146 | rich.rs:72-89; markup.rs:210-240 | present | | - |
| Mention `<@key>` shown as @Name (first 8 of key if unknown); own mention highlighted | Rich.svelte:30-34, 122-135 | rich.rs:90-104, 179-182 | present | | - |
| Click on a mention opens that person's card | Rich.svelte:33-34 | native/src/ui/rich.rs:130-160 (`Pressed::Card`), 244-262; opens `card_from_chat` | present | - | - |
| `\|\|spoiler\|\|` covered, click shows | Rich.svelte:37-47, 137-154 | rich.rs:127-142, 183-200, 245 | present | | - |
| Spoiler reachable by keyboard (Enter/Space), named `chat.spoiler.press` | Rich.svelte:40-46 | native/src/ui/rich.rs:266 (`link.role("button").label(chat.spoiler.press)`) | present | Named now; keyboard activation of a Rune link not tested here | - |
| One-line plain text for previews (spoilers as ▒▒▒) | markup.ts:271-283 | markup.rs:558-583 | present | | - |

### Term.svelte and T.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Term with explanation on hover; pointer may move onto the box | Term.svelte:49-52, 43-62 | rich.rs:253-354 | present | | - |
| Explanation opens on keyboard focus, click or tap; Escape closes only it | Term.svelte:29-36, 54-62 | native/src/ui/rich.rs (`TermHover`: `on_term`, `on_box`, `focus`, `pinned`; `term`: `on_link_hover`, `on_link`, `on_focus_change`), ui.rs (`cancel`, `term_press_outside`) | present | Opens by hover, by Tab (focus) and by a press or Return or Space (stays until a press elsewhere, Escape or the keys moving on); Escape closes only it. Where the keyboard opened it, the box stands under the term's whole box, not under the marked words alone |  |
| Dotted underline | Term.svelte:5-6 (controls.css) | native/src/ui/rich.rs (`term`: every other letter of the term underlined) | present | Rune underlines in one line only: the dashes are a letter wide, where the web's dots are a pixel |  |
| Box kept inside the window; above the term where there is no room below | Term.svelte:17-26 | native/src/ui/rich.rs (`tip_place`, `term_view`: as `place` does, from the box as it was last drawn) | present |  |  |
| Sentence with a marked place (`<link>…</link>`) drawn by the caller | T.svelte:1-17 | i18n.rs:135 (`parts`), used at chat.rs:1680-1688 | present | | - |

### Attachments.svelte and lib/files.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Up to 10 files of a message's signed meta, validated (hash, name, size, no doubles) | files.ts:142-158 | native/src/ui/chat.rs:3725-3745 (up to 20, hash checked, name made safe; no check for doubles or size >= 1) | present | Slightly different bounds | - |
| File no longer on the server: `chat.file.removed` | Attachments.svelte:101-102 | native/src/ui/rich.rs:567-570 | present | - | - |
| Picture shown inline from its thumbnail, box ≤ 400×300 in its shape | Attachments.svelte:95, 108-124 | native/src/ui/rich.rs:586-636 (picture in a 400x300 box; thumbnail, then the original) | present | - | - |
| "Loading" / error text in the picture box | Attachments.svelte:117-123 | native/src/ui/rich.rs:605-618 (`chat.loading` / `core.picture.notRead` in the box) | present | - | - |
| Click on a picture opens the viewer (`chat.file.open`) | Attachments.svelte:109-116, 178-180 | native/src/ui/rich.rs:637-645, native/src/ui/viewer.rs:226 (`Viewer::new`) | present | - | - |
| Spoiler cover over a picture, click shows, remembered for the session | Attachments.svelte:4, 104-107, 169-171 | rich.rs:450-451, 477-490 | present | | - |
| Spoiler cover over a file tile | Attachments.svelte:104-107, 169-171 | rich.rs:521-525 (name replaced by "Spoiler") | present | built with this inventory: a press uncovers the name | |
| File tile: icon, name, size, download button (`chat.file.download`) | Attachments.svelte:134-164 | rich.rs:498-541, 549-578 | present | | - |
| "filed as {name}" where the server holds it under another name | Attachments.svelte:138; files.ts:239-241 | native/src/ui/rich.rs:658-665 (`chat.file.filedAs`), native/src/ui/chat.rs:3735-3745 (`filed`) | present | - | - |
| Download saves what was checked against the signed hash | Attachments.svelte:82-93; files.ts:192 | net.rs:3032-3055 (sha-256 held to the hash, up to 2 GiB) | present | | - |
| File over 64 MB: marked `chat.file.unchecked` with tooltip, fetched straight from the server | Attachments.svelte:52, 143-145, 152-161 | net.rs:678, 4486 (always checked; nothing over 2 GiB) | present | Not needed: native checks every download | - |
| "Checking…" on the tile while it is fetched | Attachments.svelte:141-142 | native/src/ui/rich.rs:704-710 (`chat.file.checking`), native/src/ui/chat.rs:706-714 (`saving`) | present | - | - |
| Failure shown under the tile | Attachments.svelte:165 | native/src/ui/rich.rs:763-790 (`Played::Failed` under the tile), native/src/ui/chat.rs:716-745 (`saved`; known reasons in words, others cut) | present | Reasons not in the known list stay English | - |
| Play button for sound and film up to 64 MB, checked, played inline (`chat.file.play`) | Attachments.svelte:53, 75-80, 128-133, 146-150; files.ts:230-232 | native/src/film/, native/src/ui/film.rs, native/src/ui/rich.rs (`files`) | present | films of H.264, VP8, VP9 and AV1 (HEVC is a download), a sound up to 64 MiB of any length, three files at once (`film::Players`, a track of the mixer each) | - |
| A sound or film whose type says nothing is played by the ending of its name; sent with its type (`playedType`, `sentType`) | files.ts (`playedType`, `sentType`); Attachments.svelte (`kindOf`) | native/src/fetch.rs (`played_type`, `mime_of`), native/src/ui/chat.rs (`FileView.mime`) | present | native looks at a file's first bytes before its name when it sends | - |
| A film's controls come and go with the pointer, a menu of speeds (`playbackRate`, pitch kept), full screen, a player's keys (Space, K, ← →, ↑ ↓, M, F) | the browser's `<video controls>` | native/src/ui/film.rs (`controls`, `film_speeds_view`, `film_large`, `player_key`); native/src/film/mod.rs (`show_controls`, `set_rate`), film/stretch.rs | present | hidden controls still take a press; the menu holds the speeds alone (no picture-in-picture, no download); in a message under 400 points wide the volume is its button alone | - |

### Lightbox.svelte

Native today: `Dialog::Picture` (dialogs.rs:2917-2946): the name as title, a close button, the original (checked against its hash, ≤ 64 MB, fetch.rs:73, 82) fitted into 860×620, "Loading" or `core.picture.notRead`. Escape or a press beside it closes (dialogs.rs:1238-1240).

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Full-window viewer with name | Lightbox.svelte:255-259 | native/src/ui/viewer.rs:645-660 (`viewer`, pinned over the whole window, `media` fill) | present | - | - |
| Size and "i of n" (`chat.viewer.position`) | Lightbox.svelte:260-265 | native/src/ui/viewer.rs:420-432 (`chat.viewer.position`, size) | present | - | - |
| Zoom out / in buttons (`chat.viewer.zoomOut`, `zoomIn`), scale button that fits (`chat.viewer.scale`, `fit`) | Lightbox.svelte:117-118, 268-276 | native/src/ui/viewer.rs:434-465 (`chat.viewer.zoomOut`, `zoomIn`, `scale`, `fit`) | present | - | - |
| Download (`chat.file.download`) | Lightbox.svelte:277-279 | native/src/ui/viewer.rs:468-476 (`chat.file.download`, `viewer_save` 358) | present | - | - |
| Open in browser (`chat.file.openOriginal`) | Lightbox.svelte:280-284 | native/src/ui/viewer.rs (`viewer_open`), net.rs (`Cmd::OpenPicture`, `keep_to_open`) | present | On purpose: no address with the member's file key is handed to a browser. The picture is fetched again, checked against its hash, kept only if its first bytes are a PNG, JPEG, GIF or WebP, in `opened/` of the program's folder (mode 0700, the last one only), and opened in the system's picture viewer (`native.viewer.open`, `native.viewer.openHint`) | - |
| Close button (`common.close`) | Lightbox.svelte:285-287 | native/src/ui/viewer.rs:485-488 | present | - | - |
| Previous / next buttons through the pictures of the message | Lightbox.svelte:120-123, 326-333 | native/src/ui/viewer.rs:605-655 (`chat.viewer.previous`, `next`) | present | - | - |
| Keys: Escape closes; ←/→ step; `+`/`=` in, `-`/`_` out, `0` fit; Tab kept inside | Lightbox.svelte:205-241 | native/src/ui/viewer.rs:323-356 (`viewer_key`: arrows, + = - _ 0), native/src/ui.rs:3997, 4001 (Escape); Tab held by `modal_tx` | present | - | - |
| Wheel zooms at the pointer | Lightbox.svelte:189-201 | native/src/ui/viewer.rs:526-535, 157 (`wheel_factor`, Ctrl = trackpad pinch) | present | - | - |
| Drag moves a zoomed picture; two fingers pinch | Lightbox.svelte:143-168 | native/src/ui/viewer.rs:536-584 (`on_drag`, pan only when zoomed in) | present | A touch pinch with two fingers is not there (a desktop has the wheel and Ctrl) | - |
| Double click/tap toggles zoom; a tap beside the picture closes | Lightbox.svelte:170-187 | native/src/ui/viewer.rs:569-583 (`on_double_press_tx`), 516 (press beside closes) | present | - | - |
| Thumbnail shown while the original loads; "Loading" / error text | Lightbox.svelte:60-90, 321-325 | native/src/ui/viewer.rs:398-420 (preview shown while the original comes), 586-600 (`chat.loading` / `core.picture.notRead`) | present | - | - |
| Focus goes back to where it was | Lightbox.svelte:243-250 | native/src/ui.rs (`close`: `focus_when_shown` on the picture's key), ui/viewer.rs (`Viewer::opener`), ui/rich.rs (the picture is a tab stop now) | present | A picture of a message and of an ephemeral one; the ring only if the keys were last used | |

### EmojiPicker.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Floating picker at the foot on the right | EmojiPicker.svelte:61, 87-98 | dialogs.rs (`dialog_view`, `Dialog::Emoji`) | differs | Opens above the button it was asked for with, its right edge in line (below where there is no room); at the foot on the right only when that button is gone | - |
| Search field, focused at once (`chat.emoji.search`) | EmojiPicker.svelte:62-71 | emoji.rs:54-56, 142-159 | present | | - |
| Search by all words of the name, at most 120 hits | EmojiPicker.svelte:38-45 | emoji.rs:69-70, 119-125 | present | | - |
| `chat.emoji.none` when nothing fits | EmojiPicker.svelte:75 | emoji.rs:126-127 | present | | - |
| Top row: the 16 used last, filled up with eight quick ones | EmojiPicker.svelte:14-15, 35-36, 77 | emoji.rs:43, 91-103 | present | | - |
| Nine groups with translated headings | EmojiPicker.svelte:17-28, 78-81 | emoji.rs:29-41, 104-117 | present | | - |
| Tooltip with the emoji's name on each | EmojiPicker.svelte:56 | emoji.rs:73-85 (none) | present | built with this inventory | |
| A pick is remembered among the last used | EmojiPicker.svelte:47-50 | emoji.rs:183-186 | present | | - |
| Picking one already given does nothing | Chat.svelte:899-903 | emoji.rs:167-182 | present | | - |
| Escape or a press outside closes | EmojiPicker.svelte:61; actions.ts:11-40 | dialogs.rs:1238-1240; ui.rs:3051-3052 | present | | - |

### Encrypted channels: Readers.svelte, Devices.svelte, lib/mls/*

Built in the web client and the desktop app (package W) and here on the core (package N), with the words of
`client/src/locales/*/encrypted.ts`; still no server lists `mls` that is not started for a trial. The thread, Web
Locks and the browser's storage are the web client's own; here the core keeps the state on the disk. What can
go wrong here and not there (the keyring does not give the key, another program has the folder, the disk is
full) has words of its own in `native/locales`, as what a browser lacks has there. The
Android app has all of it on the same core (package A; `android/README.md`, "Encrypted channels"); there drafts
are not kept over its end, and ephemeral text is offered only while the channel has its key.

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
<<<<<<< .merge_file_izZ76w
| A channel is made encrypted: a choice in the dialog of a new text channel, never again after it, called a trial, with what it means, costs and does not do yet | Dialogs.svelte (`encrypt`) | encrypted.rs (`encrypt_choice`), dialogs.rs | present |  | - |
| It is not offered by a server without `mls`, and where this program cannot have it the dialog says why | Dialogs.svelte (`encrypt-cannot`) | encrypted.rs (`encrypt_choice`) | present |  | - |
| Lock at its row, by its id alone; a channel that not everybody sees has a struck-out eye now, here and in the file browser, and no lock | Sidebar.svelte, FileBrowser.svelte, Icon.svelte (`eye-off`) | sidebar.rs, dialogs.rs (files) | present |  | - |
| "Encrypted" in its head, which opens who can read it | Chat.svelte (`channel-seal`) | chat.rs (`chat-enc-seal`) | present |  | - |
| Its beginning: read from here on, what a browser is worth (not in a program), that it is a trial, and "Let people in" while one is alone | Chat.svelte (`encrypted-begin`) | encrypted.rs (`begin_view`) | present |  | - |
| What happened in it as lines between the messages, by their epoch, kept over a restart | Chat.svelte (`happened`), lib/mls/words.ts | chat.rs (`Row::Happened`), encrypted.rs (`line_text`), core/src/devices.rs | present |  | - |
| Messages from before this device as one line, and no more of them fetched | Chat.svelte (`closed-before`) | chat.rs (`Row::Closed`), core/src/state.rs (`older`) | present |  | - |
| A message that is not shown says why, in the log, in a quote and in a notification | lib/mls/words.ts (`shutText`) | encrypted.rs (`shut_text`) | present |  | - |
| A message that waits for a key says so; one that came too late for its key goes again without a word | Chat.svelte (`waits-for-key`), server.svelte.ts (`goOut`) | chat.rs (`waits`), core/src/enc.rs | present |  | - |
| How it stands, in place of the composer where it cannot be written in: catching up, waiting for a keeper, closed, for an admin outside, set back, broken, the server without the feature, a device that was removed or is one too many | Chat.svelte (`encrypted-state`), lib/mls/words.ts (`standing`) | encrypted.rs (`standing`, `standing_view`) | present |  | - |
| Who is new after commits were lost, with the start of their key, and the question whether that is right | Chat.svelte (`strangers-fine`) | encrypted.rs (`standing_view`) | present |  | - |
| No file, game or search there; a file that is dropped or pasted says why not | Chat.svelte (`refuseFiles`) | chat.rs (`pasted`, `in_encrypted`), game.rs | present |  | - |
| Ephemeral text, and its line above the composer | Chat.svelte (`encrypted.eph`) | chat.rs (`submit_eph`) | present |  | - |
| `@everyone` offered to keepers and moderators, and heard from them alone; mentions counted here, `+` past 200 | server.svelte.ts (`callsAll`, `countUnread`) | encrypted.rs (`calls_all`), core/src/enc.rs | present |  | - |
| Who can read it: people with their keys' start, devices and kinds, keepers, browsers and bots said, the code with a button to copy it | Readers.svelte | encrypted.rs (`readers_view`) | present |  | - |
| Let in, take out and leave, each asked first; keepers named and no longer; who waits on the server's list | Readers.svelte | encrypted.rs (`readers_question`) | present |  | - |
| Repair, with whom to leave out | Readers.svelte (`repair`) | encrypted.rs (`readers_view`) | present |  | - |
| An admin or owner outside sees the list, takes off it and deletes the channel | Readers.svelte (`readers-waiting`) | encrypted.rs (`readers_go`) | present |  | - |
| Channel settings without the list of who sees it, and with the way to who can read it | ChannelSettings.svelte | dialogs.rs (`dlg-chan-readers`) | present |  | - |
| A channel that went missing, on top of the list, with "Forget it", asked first | Sidebar.svelte (`encrypted-missing`) | encrypted.rs (`missing_view`) | present |  | - |
| An open one that goes is followed by no other channel: nobody types on in one that is not encrypted | App.svelte (`encrypted-left`), server.svelte.ts (`stayAway`) | encrypted.rs (`left`), ui.rs (`settle_selected`, `line_went`) | present |  | - |
| It stays open over a lost connection until the server has listed such channels | server.svelte.ts (`onReady`) | core/src/state.rs, ui.rs (`settle_selected`) | present |  | - |
| One's own devices in the settings, this one, when each was last there, removed after a question; ten at most; one that was removed can be used again | Devices.svelte | encrypted.rs (`devices_section`) | present |  | - |
| A new device of one's own is said on every other | Pokes.svelte (`new-device`) | encrypted.rs (`fresh_devices`) | present |  | - |
=======
| A channel is made encrypted: a choice in the dialog of a new text channel, never again after it, called a trial, with what it means, costs and does not do yet | Dialogs.svelte (`encrypt`) | – | absent | all of it | S |
| It is not offered by a server without `mls`, and where this program cannot have it the dialog says why | Dialogs.svelte (`encrypt-cannot`) | – | absent | all of it | S |
| Lock at its row, by its id alone; a channel that not everybody sees has a struck-out eye now, here and in the file browser, and no lock | Sidebar.svelte, FileBrowser.svelte, Icon.svelte (`eye-off`) | – | absent | all of it | S |
| "Encrypted" in its head, which opens who can read it | Chat.svelte (`channel-seal`) | – | absent | all of it | S |
| Its beginning: read from here on, what a browser is worth (not in a program), that it is a trial, and "Let people in" while one is alone | Chat.svelte (`encrypted-begin`) | – | absent | all of it | S |
| What happened in it as lines between the messages, by their epoch, kept over a restart | Chat.svelte (`happened`), lib/mls/words.ts | – | absent | all of it | M |
| Messages from before this device as one line, and no more of them fetched | Chat.svelte (`closed-before`) | – | absent | all of it | S |
| A message that is not shown says why, in the log, in a quote and in a notification | lib/mls/words.ts (`shutText`) | – | absent | all of it | S |
| A message that waits for a key says so; one that came too late for its key goes again without a word | Chat.svelte (`waits-for-key`), server.svelte.ts (`goOut`) | – | absent | all of it | S |
| How it stands, in place of the composer where it cannot be written in: catching up, waiting for a keeper, closed, for an admin outside, set back, broken, the server without the feature, a device that was removed, is one too many or is in use a second time | Chat.svelte (`encrypted-state`), lib/mls/words.ts (`standing`) | – | absent | all of it | M |
| Who is new after commits were lost, with the start of their key, and the question whether that is right | Chat.svelte (`strangers-fine`) | – | absent | all of it | S |
| No file, game or search there; a file that is dropped or pasted says why not | Chat.svelte (`refuseFiles`) | – | absent | all of it | S |
| Ephemeral text, and its line above the composer | Chat.svelte (`encrypted.eph`) | – | absent | all of it | S |
| `@everyone` offered to keepers and moderators, and heard from them alone; mentions counted here, `+` past 200 | server.svelte.ts (`callsAll`, `countUnread`) | – | absent | all of it | M |
| Who can read it: people with their keys' start, devices and kinds, keepers ("managers" in the texts) and in a sentence what they are, browsers and bots said, the code with a button to copy it | Readers.svelte | – | absent | all of it | M |
| Let in, take out and leave, each asked first; keepers named and no longer; who waits on the server's list | Readers.svelte | – | absent | all of it | M |
| Repair, with whom to leave out | Readers.svelte (`repair`) | – | absent | all of it | S |
| An admin or owner outside sees the list, takes off it and deletes the channel | Readers.svelte (`readers-waiting`) | – | absent | all of it | S |
| Channel settings without the list of who sees it, and with the way to who can read it | ChannelSettings.svelte | – | absent | all of it | S |
| A channel that went missing, on top of the list, with "Forget it", asked first | Sidebar.svelte (`encrypted-missing`) | – | absent | all of it | S |
| An open one that goes is followed by no other channel: nobody types on in one that is not encrypted | App.svelte (`encrypted-left`), server.svelte.ts (`stayAway`) | – | absent | all of it | S |
| It stays open over a lost connection until the server has listed such channels | server.svelte.ts (`onReady`) | – | absent | all of it | S |
| One's own devices in the settings, this one, when each was last there, removed after a question; ten at most; one that was removed, or stopped since a copy of it is in use, can be used again | Devices.svelte | – | absent | all of it | M |
| A new device of one's own is said on every other | Pokes.svelte (`new-device`) | – | absent | all of it | S |
>>>>>>> .merge_file_L9ff4J

### Ephemeral.svelte (core/src/ephemeral.rs)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Row set apart (side bar, own ground), avatar, name | Ephemeral.svelte:37-45, 122-131 | chat.rs:2385-2407, 2512-2524 | present | | - |
| Avatar / name open the person's card | Ephemeral.svelte:39, 45 | native/src/ui/chat.rs (`eph_message`: `chat-eph-face-`, `chat-eph-author-`) | present | built with this inventory | |
| Namesake tag (`people.sameName`) | Ephemeral.svelte:46-48 | native/src/ui/chat.rs:3212 (`tag` set), 3516-3523 (`name_tag`) | present | - | - |
| "Ephemeral" tag with timer icon, tooltip `chat.eph.explain` | Ephemeral.svelte:49-51 | chat.rs:2408-2416 | present | | - |
| Countdown `m:ss` / `h:mm:ss`, ticking each second; gone when it ends | Ephemeral.svelte:15-21, 52; Chat.svelte:75-82 | chat.rs:2110-2118, 2201, 2416; ui.rs:2146 | present | | - |
| "Stop sending" on one's own while files go out (`chat.eph.stop`) | Ephemeral.svelte:54-56 | chat.rs:2419-2427, 2342-2361 | present | | - |
| "Remove now" (`chat.eph.dismiss`) | Ephemeral.svelte:57-59 | chat.rs:2428-2436, 2322-2340 | present | | - |
| Text with formatting, mentions | Ephemeral.svelte:61-63 | chat.rs:2438-2443 | present | Native also folds long ones | - |
| File tile: name, progress while arriving/sending, size when there, error | Ephemeral.svelte:75-84 | chat.rs:2446-2474 | present | Percent for the bar | - |
| File download once whole | Ephemeral.svelte:85-89 | chat.rs:2486-2495, 2365-2382 | present | Asks where to save | - |
| Sound and film played in the message, the download beside the player; over when the message goes | Ephemeral.svelte (`playing`, `eph-play`) | native/src/ui/chat.rs (`eph_message`, `eph_key`), rich.rs (`play_button`, `player_box`), net.rs (`play_held`), ui.rs (`forget_gone_eph`) | present | - | - |
| Spoiler cover on a file, click shows | Ephemeral.svelte:67, 92-94 | chat.rs:2182, 2475-2485 | present | | - |
| Arrived pictures shown inline, click opens the viewer | Ephemeral.svelte:25-34, 70-74, 117-119 | native/src/ui/chat.rs:3565-3620 (`chat-eph-pic-`, 400x300 box, opens the viewer with `Wanted::Eph`) | present | - | - |
| Own status: `chat.eph.sending`, `chat.eph.sendingFiles`, `chat.eph.reachedNobody`, `chat.eph.reached` | Ephemeral.svelte:101-112 | chat.rs:2185-2198, 2508-2510 | present | | - |
| Failure line with warning icon | Ephemeral.svelte:99-100 | chat.rs:2500-2507 | present | | - |
| Reasons: stopped, sender gone, stalled, behind, access, nobody, damaged, too much | locales/en/chat.ts (chat.eph.*) | ui.rs:117-128, 1355, 1392-1396; chat.rs:2352 | present | | - |

### lib/copy.ts, lib/actions.ts, lib/util.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Copied selection formatted per message (`formatCopy`, `blocksText`, `selectedIn`) | copy.ts:15-92 | native/src/ui/rich.rs:441-486, 258 (`copy_prefix`); native/src/ui/chat.rs:2411 | present | `ui/copy.rs` | - |
| Popovers close on a press outside or Escape; a press on the opener is the opener's (`dismissable`) | actions.ts:11-40 | dialogs.rs:1238-1240; ui.rs:3042-3057 | present | | - |
| Field focused (and selected) when it appears (`autofocus`) | actions.ts:42-47 | emoji.rs:54-56; dialogs.rs (`ServerSettings::new`, `files_ask`: `set_selection` over the whole name) | present | | - |
| Clock times as the language writes them (`formatTime`) | util.ts:166, 172 | time.rs:20-36 | present | | - |
| Full date and time (`formatFull`) | util.ts:170, 313 | time.rs:81-83 | present | No seconds | - |
| Day labels (`formatDay`, `dayKey`) | util.ts:315-326 | native/src/ui/time.rs:141-152 (`day`, weekday from `date_with_weekday` 127) | present | - | - |
| Sizes: "1.5 KB", "2.3 MB", decimal mark of the language (`formatBytes`) | util.ts:185-189 | native/src/ui/chat.rs:3809-3817 (`size`, one decimal past 1 KB), native/src/ui.rs:4649 (`one_decimal`, comma in German) | present | - | - |
| Spans: "2 h 5 min", "2 d 3 h" (`formatSpan`) | util.ts:175-183 | native/src/ui/time.rs:157-173 (`span`: `2 h 5 min`, `3 d 4 h`) | present | - | - |
| Copy to the clipboard (`copyText`) | util.ts:343-365 | rich.rs:430 (`tx.copy`) | present | | - |
| Initials: first letter of the first and of the last word | util.ts:122-128 | native/src/ui/parts.rs:605-619 (`initials`: first and last word) | present | - | - |
| Faces of signs for people without a picture, with a moving mouth while speaking (`faceOf`, `TALKING`) | util.ts:101-120 | theme.rs:756-780; parts.rs:501-520 | present | | - |
| Colour of a person from their key (`hueOf`) | util.ts:91-98 | theme.rs:746 | present | | - |
| Short key `abcd·efgh` (`shortId`) | util.ts:130 | native/src/ui/chat.rs:213-218 (`short_id`: `abcd·efgh`, used in chat, member list, settings) | present | - | - |
| Safe file names (`safeFileName`) | files.ts:97-104 | fetch.rs:432-450 | present | | - |
| Other helpers of util.ts (`cleanName`, `nameError`, `preparePicture`, `prepareCard`, `extractInviteCode`, `settle`, storage) | util.ts:51-88, 133-311, 335-341 | belong to settings, profile and invite dialogs | - | Outside this slice's views; not judged here | - |

## Inventory: sidebar, rail, connection states, voice, screens, soundboard

Electron = Svelte client (`client/src/...`), Native = `native/src/...` (and `core/src`). Verified in code, not in README/RELEASE.
Status: **present**, **partial**, **absent**, **differs** (otherwise on purpose; the line says why), **in work** (another session builds it; current state described), **n/a** (only makes sense in a browser).
Size: S (< ~50 lines, certain), M, L. Paths are relative to the repository's root.

Things the task asked about that do **not exist in the Electron client either** (grep `ondrag|ondrop|draggable|contextmenu|PictureInPicture|window.open` over `client/src`): drag and drop of channels, of servers, of people between voice channels (no `voice_move` action in `client/src/lib/protocol.ts:256-257`, only `voice_mute`/`voice_kick`); a context menu on a server icon; pop-out and picture-in-picture of a screen; soundboard search and favourites; collapsing the Text/Voice sections (only the DM lists and the banner fold); a noise-suppression toggle in the sidebar (it is in the settings). The only drop target is files onto the chat (`Chat.svelte:1018`), the only context menu is the person menu (`lib/people.svelte.ts:168-179`). A channel's menu is in both: a right click, the Menu key, Shift+F10 or a finger held on a channel's row offers a voice channel's messages, Mark as read (where it is unread), Copy name, and Files, Settings and Delete where one may; the row itself has no buttons (`sidebar::channel_menu`; `e2e.rs` copies a name with it).

### Sidebar.svelte: header and server menu

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Server name as a button, chevron on hover, opens menu under it | components/Sidebar.svelte:206-216 | ui/sidebar.rs:66-123 | present | native: the chevron is always there, in text_3, lit while pointed at or open, so that the name is seen to open a menu |  |
| Menu closes on Escape / press elsewhere | Sidebar.svelte:218 (`dismissable`) | ui.rs:4572; ui/dialogs.rs:1177-1286 | present | native: the entry that has the keys has a ring in the accent inside its edge besides the ground the pointer also lights, so the entry Return presses is never in doubt |  |
| Menu: Invite people (`canInvite`) | Sidebar.svelte:219-228 | ui/sidebar.rs:1017-1023; ui.rs:377-386 | present | native: the entries stand in groups with a line between each two: invite, files · new channels · server settings, groups, moderation, notifications · copy address · leave, remove from list (red, set apart); the web has one list in another order |  |
| Invite dialog: one's own open invites, each with Revoke | MyInvites.svelte | ui/dialogs.rs (`my_invites`) | present |  |  |
| Menu: Files (some channel with `manage_messages`, feature `files`) | Sidebar.svelte:229-238 | ui/sidebar.rs:1024-1033 | present |  |  |
| Menu: Groups and access (admin, feature `acl`) | Sidebar.svelte:239-248 | ui/sidebar.rs:1034-1044 | present |  |  |
| Menu: Notifications (feature `read`) | Sidebar.svelte:249-258 | ui/sidebar.rs:1045-1064 | present |  |  |
| Menu: Moderation (mod and up, feature `mod`) | Sidebar.svelte:259-268 | ui/sidebar.rs:1065-1079 | present |  |  |
| Menu: New text channel / New voice channel (admin) | Sidebar.svelte:269-286 | ui/sidebar.rs:1080-1101 | present |  |  |
| Menu: Server settings (owner only) | Sidebar.svelte:287-296 | ui/sidebar.rs:1102-1116 | present |  |  |
| Menu: Copy address (clipboard) | Sidebar.svelte:297-299 | ui/sidebar.rs:1117-1127 | present |  |  |
| Menu: Leave server (confirm; `act`, not owner) | Sidebar.svelte:99-110, 300-304 | ui/sidebar.rs:1129-1145; ui/dialogs.rs:596 | present |  |  |
| Guest mode: "You are a guest here…" above the channels; a heading with nothing under it is not shown to a guest | Sidebar.svelte:268-269, 329; Chat.svelte:1120 | ui/sidebar.rs (`channel_list`, `guest-note`) | present | native: said above the channels, the web says it in the chat |  |
| Menu: Remove from list (confirm) | Sidebar.svelte:112-114, 305-307 | ui/sidebar.rs:1146-1160; ui/dialogs.rs:599 | present |  |  |
| Title "Schatter" when there is no server | Sidebar.svelte:311 | ui/sidebar.rs:32-54 | present |  |  |
| Header in the DM view: title + "New direct message" plus | Sidebar.svelte:192-204 | ui/inbox.rs:372-402; ui/sidebar.rs:25-31 | present |  |  |
| Server picture (banner) above the channels, click folds/unfolds, tooltip show/hide, kept in settings | Sidebar.svelte:315-335 | ui/sidebar.rs (`banner`, `banner_height`) | present | As wide as the list, as high as the picture is in its own shape, at most 45 % of the window; folded, a bar of 16 points with a chevron. No `aria-expanded` | |

### Sidebar.svelte: direct messages

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| DM list per server, server label when several | Sidebar.svelte:338-349 | ui/inbox.rs:166-209 | present | native: with one server the direct messages have no head of their own under the column's title, which says the same (and so do not fold); the archive below stands 16 apart by the list's gap, so nothing moves when it comes or goes |  |
| Fold the DM list / the archive (count or dot on the folded head) | Sidebar.svelte:122-148 | ui/inbox.rs:232-280 | present |  |  |
| DM row: avatar, name, mention count or unread dot; hover/right-click person card | Sidebar.svelte:150-171 | ui/inbox.rs:293-345 (`card::rests`) | present | a rest of the pointer opens the card, right click the person menu | |
| Archive / unarchive a conversation (feature `archive`) | Sidebar.svelte:172-182 | ui/inbox.rs:147-161, 285, 338-364 | present | native: the tooltip says that a new message brings it back (`native.dm.archiveHint`) |  |
| Empty hint "No direct messages yet" | Sidebar.svelte:348 | ui/inbox.rs:182-187 | present |  |  |

### Sidebar.svelte: text channels

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Section head "Text" + plus (admin) | Sidebar.svelte:351-363 | ui/sidebar.rs:237-251, 1175-1182 | present |  |  |
| Row: `#` or lock (restricted), name, opens channel | Sidebar.svelte:365-373 | ui/sidebar.rs:252-262, 446-464 | present |  |  |
| Mention count badge, else unread dot | Sidebar.svelte:374-378 | ui/sidebar.rs:295-299 | present |  |  |
| Files in the channel's menu (`manage_messages`) | Sidebar.svelte (`channel-menu`) | ui/sidebar.rs (`channel_menu`) | present | the row has no buttons, so that the name has its width |  |
| Settings in the channel's menu (admin + `acl`) | Sidebar.svelte (`channel-menu`) | ui/sidebar.rs (`channel_menu`) | present |  |  |
| Delete in the channel's menu (admin) with confirm | Sidebar.svelte (`channel-menu`) | ui/sidebar.rs (`channel_menu`) | present |  |  |

### Sidebar.svelte: voice channels and who is in them

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Section head "Voice" + plus (admin) | Sidebar.svelte:409-421 | ui/sidebar.rs:303-318 | present |  |  |
| Join: double click with a mouse, single tap/pen/key; single click opens the channel's text | Sidebar.svelte:71-74, 425-437 | ui/sidebar.rs:319-371 | present | a click on the channel one is in does nothing, as on the web (hang-up leaves); `sidebar.channel.joinHint` is the tooltip |  |
| Row lit while in that call (`aria-pressed`) or while its text is open (`aria-current`) | Sidebar.svelte:423-428 | ui/sidebar.rs:320-340 | present |  |  |
| A voice channel's text: mention count / unread dot on its row, "Messages of …" in its menu | Sidebar.svelte (`channel-menu`) | ui/sidebar.rs (`channel_menu`) | present | on the read marks of voice chats; native: the dot is not shown while that chat is open (as a text row) |  |
| Settings in a voice channel's menu (admin + `acl`) | Sidebar.svelte (`channel-menu`) | ui/sidebar.rs (`channel_menu`) | present |  |  |
| Delete in a voice channel's menu with confirm | Sidebar.svelte (`channel-menu`) | ui/sidebar.rs (`channel_menu`) | present |  |  |
| Channels open to guests are marked for members while guest mode is on (text and voice) | Sidebar.svelte:186-190, 293, 358 | ui/sidebar.rs (`guests_mark`); ui.rs (`marks_guests`) | present | native: the word, the web a sign |  |
| Occupants listed by name under the channel | Sidebar.svelte:476-477; server.svelte.ts:778 | ui/sidebar.rs:520-523 | present |  |  |
| Avatar with speaking ring (only in the call one is in) | Sidebar.svelte:485-495 | ui/sidebar.rs:526-548 | present |  |  |
| State icon + tooltip: muted by moderator / may not speak here / deafened / muted | Sidebar.svelte:36-37, 497-503 | ui/sidebar.rs:555-582 | present |  |  |
| Click an occupant: person card (profile, message, poke, volume when in the same call, moderation) | Sidebar.svelte:487 (`use:person`); PersonCard.svelte:460-470 | ui/sidebar.rs:623-647; ui/members.rs:311-340 | present |  |  |
| Hover an occupant: card after a rest; right click / menu key: person menu | lib/people.svelte.ts:152-173 | ui/sidebar.rs:626-657 (`card::rests`; right click: `open_person_menu`) | present | Tab and Return open the card too | |
| Per-person volume 0-200 % (slider, saved per user) | PersonCard.svelte:460-470; voice.svelte.ts:455-488 | ui/members.rs:640-720 (`card-volume` slider, 5 % steps); net.rs:2496 | present |  |  |
| Per-person local mute | none (volume 0 only) | none (volume 0 only) | present | same on both | |
| Moderator: mute in voice / disconnect from voice | PersonCard.svelte:669-672 | ui/members.rs:1032-1061 (menu and card of the occupant) | present |  |  |
| Watch / stop watching a screen (button on the occupant, only in the same call) | Sidebar.svelte:505-524; voice.svelte.ts:623-638 | ui/sidebar.rs:583-608; ui.rs:3159 | present |  |  |
| "Sharing a screen" mark where one cannot watch (not in the call, or oneself) | Sidebar.svelte:525-529 | ui/sidebar.rs (`quiet_mark`) | present | the same sign as the button above, in size, place and colour; the accent only for a screen that is watched |  |
| At most nine screens and cameras watched, together | voice.svelte.ts (`mayWatch`, the server's `limits.watched`; no limit where it names none) | ui.rs (`MAX_WATCHED`, 9, and `limits.watched`; notice `voice.camera.most`), net.rs `MAX_DECODERS` | present | each is a decoder thread of its own here, so the nine hold on an older server too | |

### Sidebar.svelte: voice panel

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Status line: Sharing your screen / May not speak here / Muted by a moderator / Voice connected / Connecting / Reconnecting | Sidebar.svelte:42-56, 552 | ui/sidebar.rs:739-764 | present |  |  |
| Status "Voice unavailable" + error text + Dismiss (x) while failed | Sidebar.svelte:553-554, 641-649; voice.svelte.ts:1113-1122, 1182-1183, 1223-1224 | ui/sidebar.rs:657-701; ui.rs:1646-1649; net.rs:3983 | present |  |  |
| Second line: channel name, " · server" when it is another server | Sidebar.svelte:561-565 | ui/sidebar.rs:765-781 | present | native: in the call, the microphone's state first: "Mic on · Lounge", "Muted · …", "Deafened · …" (`native.voice.*`) |  |
| Second line: passing notice (6 s) | Sidebar.svelte:58-63, 555-556 | ui.rs:4184-4190; ui/chat.rs:2719 | present | shown over the middle also with no channel open |  |
| Second line: what the share sends (`1080p · 60 fps · 7.8 Mbit/s`), tooltip with detail | Sidebar.svelte:557-560; voice.svelte.ts:164-175, 1569-1611 | ui/sidebar.rs:930-935; ui.rs:4613-4646; net.rs:542-610 | present | detail names GPU or processor (`voice.share.detailGpu`/`detailCpu`) and the limit |  |
| Mute / Unmute button | Sidebar.svelte:570-583; voice.svelte.ts:427-438 | ui/sidebar.rs:789-807; ui.rs:4023 (Ctrl+M) | present |  |  |
| Mute button disabled, mic-off icon and label of the reason while silenced | Sidebar.svelte:569-582 | ui/sidebar.rs:789-807 | present |  |  |
| Microphone not sent while silenced | voice.svelte.ts:920-933 | net.rs:3825-3829, 2553-2562 | present |  |  |
| Deafen / Undeafen button | Sidebar.svelte:584-594; voice.svelte.ts:440-453 | ui/sidebar.rs:812-829 | present |  |  |
| Soundboard button (feature `sound`), lit while open | Sidebar.svelte:595-609 | ui/sidebar.rs:830-853; ui.rs:1751 | present | native: while open it is lit on a fill, not in the web's red, which reads as something switched off |  |
| Share button: starts a share / stops it; lit while sharing | Sidebar.svelte:610-639 | ui/sidebar.rs:854-909 | present |  |  |
| Share button disabled with "You may not share your screen here" (no `share` permission or silenced), and while not connected | Sidebar.svelte:611, 618-631; voice.svelte.ts:400-402 | ui/sidebar.rs:725-736, 808-811, 860-873 | present |  |  |
| Share button hidden where capture does not exist | Sidebar.svelte:610; voice.svelte.ts:386-388 | ui/sidebar.rs:854-909 | n/a | capture exists on every platform native is built for (Linux X11/Wayland, Windows: crates/video/src/capture_windows.rs); the button is always drawn |  |
| Share menu "What do you share?": Text and code / A game or video (asked every time, remembered) | Sidebar.svelte:29-34, 651-659; voice.svelte.ts:499-506 | ui/dialogs.rs:1347-1440; ui/sidebar.rs:877-908 | present | on purpose, beyond the web: the menu's first line says what a share carries ("Shares: the whole screen · pointer · no sound") with Change beside it, which opens the target, the pointer and the sound in place (`share_start`, `share_summary`); a browser asks those itself |  |
| Share menu: which programs' sound (ShareSound) | Sidebar.svelte:660 | ui/dialogs.rs:1440-1530 | present |  |  |
| Picking the screen/window | Electron picker `desktop/main.js:524-538` | ui/dialogs.rs:1347-1420; ui.rs:2755 | present | radio buttons under "Screen or window" (`parts::radio`); sharp or smooth the same, at a right click |  |
| Show the mouse pointer in the share | browser's default | ui/dialogs.rs:1500 | present | said in the share menu's first line too |  |
| Own share preview in the panel | Sidebar.svelte:663-665 | ui/sidebar.rs:938; ui/screens.rs:298-337 | present |  |  |
| Leave voice (hang up) | Sidebar.svelte:641-649; voice.svelte.ts:416-425 | ui/sidebar.rs:910-914; net.rs:2411 | present | native: in the red of what ends something (`danger`, a light red ground under the pointer), a little apart from the switches |  |
| Error note that stays after voice ended (kicked, moved, refused…), click dismisses | Sidebar.svelte:667-671; voice.svelte.ts:1016-1017, 1043 | ui/sidebar.rs:657-675; ui.rs:1646-1649 | present | a click puts it away |  |
| Missing microphone / speakers said in the panel | error text (voice.svelte.ts:237-254) | ui/sidebar.rs:939-944 | present |  |  |
| Me bar: avatar (speaking ring), name, gear on hover, opens settings | Sidebar.svelte:673-684 | ui/sidebar.rs:949-997 | present |  |  |
| Collection button with count of cases waiting | Sidebar.svelte:685-700 | ui/sidebar.rs:992; ui/cases.rs:994-1018 | present |  |  |

### ServerRail.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Direct messages button with mention count / unread dot, rule under it | ServerRail.svelte:9-25 | ui/rail.rs:18-76 | present | native: the tooltip stands right of the tile, not over the one below; the unread dot at the top right of the tile, as the web's |  |
| A button per server: picture or initials, tooltip name, opens it | ServerRail.svelte:26-41 | ui/rail.rs:96-177 | present | native: initials in a medium weight; the tooltip right of the tile |  |
| Server in view: rounded square in the accent | ServerRail.svelte:29, 86-88 | ui/rail.rs:116-153 | present |  |  |
| Dimmed while not ready | ServerRail.svelte:30 | ui/rail.rs:125-127 | present |  |  |
| Mention count badge, else unread dot (not for the server in view) | ServerRail.svelte:42-46 | ui/rail.rs:154-166 | present | native: the dot at the top right of the tile (4 from either side), as the web's |  |
| Add a server (plus) | ServerRail.svelte:49-57 | ui/rail.rs:178-191 | present | native: its tooltip right of it; the dialog says under the field what a server sees and that one is the same person on every server (`native.addServer.sees`) |  |
| Right click a server: its menu | none | ui/rail.rs:170-175 | present | native extra |  |
| Right click a channel: its menu (Mark as read, Copy name, Files, Settings, Delete) | none | ui/sidebar.rs (`channel_menu`, `open_channel_menu`) | present | native extra; the Menu key and Shift+F10 open it on the row that has the keys |  |
| Next server by key | none | ui.rs:4019 (Ctrl+PageDown) | present | native extra |  |

### ConnState.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Open-navigation button (narrow screens) | ConnState.svelte:23-25 | none | n/a | | |
| Watched screens stay above the state | ConnState.svelte:28 | ui.rs:4184-4192 | present |  |  |
| No server: "Add a server to begin." + button | ConnState.svelte:31-33 | ui/dialogs.rs:3535-3547 | present |  |  |
| Invite only: text (or the server's error), field, Join (disabled while empty) | ConnState.svelte:34-47 | ui/dialogs.rs:3681-3722 | present | native also takes a claim code |  |
| Error: message + Try again | ConnState.svelte:48-54 | ui/dialogs.rs:3724-3763 | present |  |  |
| Identity changed: "Trust the new identity" | ConnState.svelte:50-51 | ui/dialogs.rs:3731-3749 | present | native shows Try again beside it |  |
| Offline: "{name} cannot be reached. Trying again (attempt {tries} of {limit})." + Try now | ConnState.svelte:55-57 | ui/dialogs.rs:3624-3660; ui/sidebar.rs:173-192; retry.rs:8 | present | after 8 failures it says "Unreachable" (`core.conn.unreachable`) with Try again, ui/dialogs.rs:3662-3678 |  |
| Ready without channels: "No text channels here yet." | ConnState.svelte:58-59 | ui/dialogs.rs:3611 | present |  |  |
| Connecting: breathing mark + "Connecting to {name}" | ConnState.svelte:60-63 | ui/dialogs.rs (`conn_view`), ui/parts.rs (`breath`) | present | A dot of 8 points that fades to a quarter and back in 1.8 s; still where less motion is wanted (the setting or the system's) | |
| "Remove from list" under every state that is not ready | ConnState.svelte:65-69 | ui/dialogs.rs:3571-3588 (used in each state but ready) | present |  |  |
| Tries again at once when the network returns (`online` event) | lib/app.svelte.ts:204 | none (retry.rs waits out its own delays) | present | `online.rs` (a route out back again, looked at every 2 s) |  |
| Reconnecting note above the channels | none (state page) | ui/sidebar.rs:173-192 | present | native extra |  |

### Welcome.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Mark and "Schatter" heading | Welcome.svelte:19-20 | ui.rs:4101-4125 | present |  |  |
| Name field, focused, length limit | Welcome.svelte:21-32 | ui.rs:4126-4141 | present |  |  |
| What a server would refuse is said (`core.name.empty/long/invisible`), Continue disabled | Welcome.svelte:9, 33-34; lib/util.ts:147-164 | ui.rs:4113-4118, 4142; names.rs:71-84 | present |  |  |
| Continue / Enter | Welcome.svelte:11-14, 34 | ui.rs:4084-4097, 4143-4160 | present |  |  |
| Hint "No account, no email…" | Welcome.svelte:35 | ui.rs:4161 | present |  |  |

### VoiceStage.svelte (people of a voice channel on its text page)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Fire in letters: embers / low / high while someone speaks; still with less motion | VoiceStage.svelte:21-35, 63-74, 125 | ui/screens.rs:417-463, 723-749 | present |  |  |
| Seats around the fire, "+N" when out of room | VoiceStage.svelte:76-94, 127-147 | ui/screens.rs:465-582, 750-779 | present |  |  |
| Each person: avatar, speaking, state icon, opens their card | VoiceStage.svelte:100-119 | ui/screens.rs:644-719 | present |  |  |
| Shared screens as a "TV" with viewers seated before it; "Watch screen" button; own capture live in it | VoiceStage.svelte:39-62, 150-181 | ui/screens.rs:780-838 | present |  |  |
| "Nobody is in {name}." and "Join voice" button | VoiceStage.svelte:183-194 | ui/screens.rs:848-867 | present |  |  |
| Stage hidden while a screen is watched | VoiceStage.svelte:96-97, 121 | ui/screens.rs:624-626 | present |  |  |

### CameraTile.svelte, CameraPicture.svelte, CameraDialog.svelte, CameraSettings.svelte

| What | Web | Native | Status | Note | Size |
|---|---|---|---|---|---|
| Camera button in the voice panel, red while it is on; off with a reason where one may not share; none for a guest | Sidebar.svelte | ui/cameras.rs (`camera_button`) | present | | |
| "Your camera is on", "Sharing your screen and camera" over the panel | Sidebar.svelte | ui/sidebar.rs | present | | |
| The question before it goes on: the picture, which nobody sees yet, the choice of camera, that stills go out | CameraDialog.svelte | ui/cameras.rs (`camera_view`) | present | | |
| It ends with the call, however that ended; goes along into the same call made anew at once, said to be on and with its button at work, for 20 s; off with a word where the server is away; the question closes with its call | voice.svelte.ts (`release`, `lost`), camera.svelte.ts | net/camera.rs (`camera_settles`), ui.rs | present | a screen waits 45 s here, also for a server that is away, then ends with a word; in a browser it ends with the way to the server | |
| What only its owner looks at stops with the window out of sight, with the question; one that is on stays on | camera.svelte.ts (`outOfSight`) | ui.rs (`hide`) | present | here with the window hidden to the tray; in a browser also with the tab | |
| Settings: camera, resolution, frame rate, a look at it, whether the question comes | CameraSettings.svelte | ui/cameras.rs (`camera_tab`) | present | | |
| Tiles: one's own as a mirror with who watches and a button to end it; the others as a still, live on a press, back on the next | CameraTile.svelte | ui/cameras.rs (`camera_tile`) | present | | |
| Live ones large where no screen is watched, else everyone in a row under the screens | ScreenStage.svelte | ui/cameras.rs (`cameras_placed`), ui/screens.rs (`stage_view`) | present | | |
| A live camera on the full screen | CameraTile.svelte | ui/cameras.rs, ui.rs (`fill_screen`) | present | | |
| In which size a watched camera or screen comes: automatic, always large, always small | SizeChoice.svelte | ui/sizes.rs (`size_button`, `size_menu`) | present | in a window of its own the button goes on to the next choice, since that window has no menus (ui/apart.rs) | |
| Words over a picture that is not in the size one wished for, and why | SizeNote.svelte | ui/sizes.rs (`note`) | present | | |
| Switch between the front and the back camera of a phone | CameraTile.svelte | — | n/a | a desktop has neither; its cameras are in the list | |
| Cameras are read | the browser | crates/video/src/camera_linux.rs (V4L2), camera_windows.rs (Media Foundation) | present | Linux run against a stand-in, Windows only compiled (Known gap 39) | |

### ScreenStage.svelte, ScreenTile.svelte, Viewers.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Watched screens above the messages, one large or a grid | ScreenStage.svelte:13-29, 42-44 | ui/screens.rs:25-56; ui/chat.rs:2442, 2462 | present |  |  |
| "Waiting for the screen" until pictures come | ScreenTile.svelte:81-83 | ui/screens.rs:72 | present |  |  |
| Name of whose screen it is | ScreenTile.svelte:86 | ui/screens.rs:146-150 | present |  |  |
| Viewer count (eye) top right, names on hover/focus | Viewers.svelte:9-29 | ui/screens.rs:156-165, 246-266 | present | names as a tooltip |  |
| Screen sound volume 0-200 % (slider, step 5), percent shown, saved per user | ScreenTile.svelte:88-104; voice.svelte.ts:640-681 | ui/screens.rs (`sound_controls`, `set_screen_volume`); net.rs:2476 | present | A slider from 0 to 200 % in steps of 5, 88 points wide, with the number beside it; moving it takes the mute away |  |
| Mute / unmute a screen's sound (not kept) | ScreenTile.svelte:105-114 | ui/screens.rs:181-209 | present |  |  |
| Sound controls only where the screen has sound | ScreenTile.svelte:24, 88 | ui/screens.rs:75-78 | present |  |  |
| Deafen silences screen sound too | voice.svelte.ts:652-653 | net.rs:3830-3850 (`capture`/mixer); crates/audio/src/mixer.rs | present |  |  |
| Full screen for one tile (button, double click), leave full screen | ScreenTile.svelte:57-60, 80, 127-135 | ui/screens.rs:107-120, 141-144; ui.rs:3130-3156 | present |  |  |
| A watched screen in a window of its own, of any size, and back (button; closing it) | lib/apart.svelte.ts; ScreenTile.svelte | ui/apart.rs; stage.rs (`apart`) | present | both the same; keys pressed in it do in native what they do in the program's window; the web client's are the browser's |  |
| All watched screens in full screen together | ScreenStage.svelte:10, 26; ScreenTile.svelte:116-126 | ui/screens.rs:91-106; ui.rs:3130 | present |  |  |
| Pointer hidden on a full screen while the controls are gone | ScreenTile.svelte:247-249 (`.tile.full:not(.active) { cursor: none }`) | none (the controls fade, ui/screens.rs:276-294; the pointer stays) | present | ui/screens.rs `tile_cursor`: hidden once the pointer rests on a full screen |  |
| Escape leaves full screen | browser | ui.rs:4581-4583 | present |  |  |
| Stop watching (x) | ScreenTile.svelte:136-144 | ui/screens.rs:121-126 | present |  |  |
| Controls fade when the pointer rests 2.5 s | ScreenTile.svelte:47-55, 75-77 | ui/screens.rs:63-66, 133-138, 276-294, 413 | present |  |  |
| A watched screen closes when its share ends or its owner leaves | voice.svelte.ts:1073-1074 | ui.rs:1951-1960 | present |  |  |
| Watched screens asked again after voice reconnects | voice.svelte.ts:956-959, 1091, 1214-1215 | ui.rs:1664-1675; net.rs:2643-2660 | present |  |  |
| Pop-out / picture-in-picture | none | none | present | neither has it | |
| Watch / stop watching by key | none | ui.rs:4043 (Ctrl+Shift+W) | present | native extra |  |

### SharePreview.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Small picture of one's own share in the voice panel (still, renewed every 30 s) | SharePreview.svelte:14-46, 64 | ui/screens.rs:298-337 | present | live, not a still |  |
| Click: the share large and live in a dialog ("Your shared screen") | SharePreview.svelte:56-65, 71-76 | ui/screens.rs:316, 339-409 | present |  |  |
| Who watches one's own share (count, names on hover) | SharePreview.svelte:66-68 | ui/screens.rs:318-333, 376-381 | present | count on the preview, names as a tooltip |  |

### ShareSound.svelte (which programs a share carries the sound of)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Shown only where programs can be told apart (Linux/PipeWire) | ShareSound.svelte:6-27, 42 | ui/dialogs.rs:1440-1530; crates/share/src/sound_linux.rs | present |  |  |
| List renewed while open (2 s) | ShareSound.svelte:21-22 | ui.rs:2134-2139 | present |  |  |
| "Every program" checkbox | ShareSound.svelte:47-55 | ui/dialogs.rs:1451 | present |  |  |
| A checkbox per program, "name · title"; picked ones stay listed as "not playing now" | ShareSound.svelte:31-34, 56-66 | ui/dialogs.rs:1460-1480 | present |  |  |
| "Nothing is playing right now…" | ShareSound.svelte:67-69 | ui/dialogs.rs:1473 | present |  |  |
| Explanation behind the label (`voice.sound.tip`) | ShareSound.svelte:44-46 | ui/dialogs.rs:1526 | present | shown as a tooltip |  |
| A running share follows the pick at once | voice.svelte.ts:695-700 | ui.rs:1091-1103; net.rs:4056 | present |  |  |
| Share with or without sound at all | browser picker | ui/dialogs.rs:1511-1520 | present |  |  |

### Soundboard.svelte and lib/sounds.svelte.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Panel beside the voice controls; title; close (x) | Soundboard.svelte:128-154 | ui/soundboard.rs:340-373, 413-447 | present |  |  |
| Closes on a press elsewhere, on Escape, and when a dialog opens | Soundboard.svelte:46-49, 133 | ui/soundboard.rs:441-445; ui.rs:3254, 4587 | present |  |  |
| Soundboard volume 0-100 % (slider), applies to a sound that plays | Soundboard.svelte:137-147; voice.svelte.ts:903-907 | ui/soundboard.rs:310-337; net.rs:3906 | present | slider; a sound that plays goes on at the new volume (test net.rs:5905) |  |
| Edit / Done mode | Soundboard.svelte:148-150 | ui/soundboard.rs:353-368 | present |  |  |
| Hint when it cannot play: join first / silenced / no mixer | Soundboard.svelte:155-163 | ui/soundboard.rs:119-121, 426-436 | present | on purpose, beyond the web: when it can, "Plays to everyone in {channel}" stands there instead |  |
| Pads disabled while it cannot play | Soundboard.svelte:179, 227 | ui/soundboard.rs:201-203, 257 | present |  |  |
| Problems said in the board (`role="alert"`) | Soundboard.svelte:164 | ui/soundboard.rs:514, 535-537 (as notices) | present |  |  |
| "Mine" with "n of m" places for the role | Soundboard.svelte:168; server.svelte.ts:3161-3164 | ui/soundboard.rs:374-401 | present |  |  |
| Own pad: colour, name, plays; dimmed and "fewer places" tooltip beyond the role's places | Soundboard.svelte:170-185 | ui/soundboard.rs:186-221 | present | on purpose: a pad's name is dark on a pale colour, white on a deep one (`parts::ink_on`); the web writes white on all |  |
| Pad lit while its sound plays | Soundboard.svelte:174, 178, 222, 226 | ui/soundboard.rs:121, 165-167, 196, 244-252; ui.rs:1751 | present |  |  |
| Press a playing pad again: stops; another pad: replaces | voice.svelte.ts:809-812 | net.rs:2880-2896 | present |  |  |
| Add an own sound (file picker, audio only, 5 MB, name from the file, next colour) | Soundboard.svelte:72-77, 186-190, 212; sounds.svelte.ts:51-62 | ui/soundboard.rs:222-228, 672-708; store.rs:930 | present |  |  |
| Hint "kept on this device" / "your role has no places" | Soundboard.svelte:192-196 | ui/soundboard.rs:393-400 | present |  |  |
| Edit own: name (32), colour, delete | Soundboard.svelte:197-211 | ui/soundboard.rs:290-295, 487-550, 575-670 | present | any colour: palette of 44 plus a hex field, each colour a radio named by it, 24 px, the chosen one ringed; on purpose, Delete asks first in place ("Delete this sound?") |  |
| Own sounds kept locally (IndexedDB / files), storage errors said | sounds.svelte.ts:17-86 | store.rs:905-990 | present |  |  |
| Own sounds of the desktop app taken over (they sit in its IndexedDB) | sounds.svelte.ts:17-86; desktop profile `IndexedDB/` | migrate.rs:13-14, 168-170, 232 (only found and said: `sounds_left`; not copied) | present | `idb.rs`, migrate.rs `take_sounds` (at most 64, 5 MB each; what does not read is counted and said) |  |
| Server sounds listed, play (fetched from `/api/file/<hash>`) | Soundboard.svelte:66-70, 215-233 | ui/soundboard.rs:229-280; net.rs:2896-2950 | present |  |  |
| "No sounds for your role" | Soundboard.svelte:240-242 | ui/soundboard.rs:406-408 | present |  |  |
| Add a server sound (admin): size limit said, name cleaned to the server's limit, `sound_add` | Soundboard.svelte:89-108, 234-238 | ui/soundboard.rs:281-289, 710-760 | present | name cleaned and cut to the server's limit; a name the server refuses falls back to the default name |  |
| Edit a server sound (admin): name, colour, who may play (everyone / mods / admins), delete: `sound_update`, `sound_delete` | Soundboard.svelte:110-125, 243-273 | ui/soundboard.rs:296-308, 517-550, 648-669 | present | a name the server refuses is said before sending (`names::error`); on purpose: who may play is a three-part segmented control, not three boxes, and Delete asks first in place ("Delete this sound for everyone?") |  |
| Server pads not editable without admin | Soundboard.svelte:227, 244 | ui/soundboard.rs:262-280 | present |  |  |
| Sound mixed into what is sent, heard by oneself, microphone gate shut meanwhile | voice.svelte.ts:825-842, 866-879, 920-933 | net.rs:2880-2960, 3825-3850 | present |  |  |
| Decoded sounds kept for the next press, bounded | voice.svelte.ts:849-864 (64 MB) | net.rs:329-330 (16 sounds); sounds.rs:20-25 (5 MB, 30 s) | present |  |  |
| "This sound could not be played." | voice.svelte.ts:843-846 | net.rs:2935-2960 (`people.sound.failed`) | present |  |  |
| A sound stops when one is silenced or leaves | voice.svelte.ts:1054-1055, 1272-1273 | net.rs:2553-2559, 2872 | present |  |  |
| Search, favourites | none | none | present | neither has it | |

### lib/voice.svelte.ts: the call

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| One call across all servers; joining another leaves the first | voice.svelte.ts:256-260, 408-414 | net.rs:2405-2410; ui.rs:3072-3090 | present |  |  |
| `voice_join` with an offer, answer/offer exchange (`voice_sdp`) | voice.svelte.ts:1151-1170, 947-980 | net.rs:3576-3660; core/src/voice.rs:872, 1120 | present |  |  |
| `voice_leave` | voice.svelte.ts:1241 | net.rs:2411-2415, 3799 | present |  |  |
| `voice_state` {muted, deafened} | voice.svelte.ts:1692-1695 | net.rs:3781-3797, 2416-2425 | present |  |  |
| Join muted (setting) | voice.svelte.ts:412 | ui.rs:3092-3100 | present |  |  |
| Push to talk: key down/up in the window, released when the window loses focus | voice.svelte.ts:367-374, 1697-1703 | ui.rs:3232, 4062-4082, 3912-3918; net.rs:2426-2428, 3825-3829 | present |  |  |
| The key to talk while another program is in front: off at first, looked at and not taken (X11, Windows), said by the desktop's portal under Wayland, let go of with the call, the window, the lock, the mode | desktop/talk.js, dbus.js, main.js (`talkKey`); voice.svelte.ts (`heldElsewhere`); app.svelte.ts (`bridgeTalkKey`) | elsewhere.rs, elsewhere/x11.rs, portal.rs, windows.rs; ui.rs (`tend_elsewhere`); net.rs (`TalkElsewhere`, `elsewhere_due`); tests/elsewhere.rs | present | the key is kept by what it types, the web's by its place (`KeyboardEvent.code`): each finds it on the layout in use. A browser has no way and keeps the hint that says so. Not tried on a real Windows or Wayland desktop |  |
| Voice gate: always / when I speak / push to talk, threshold and hold | voice.svelte.ts:920-933, 1729-1770 | net.rs:2429-2440, 1395; ui.rs:3197; crates/gate | present | settings page: other slice; native adds Ctrl+G (ui.rs:4026) |  |
| Microphone level, gate open, test and monitoring | voice.svelte.ts:265-280, 768-797, 909-913 | net.rs:2618-2640, 4576-4640 | present |  |  |
| Echo cancellation / noise suppression / automatic gain (browser constraints) | voice.svelte.ts:1187-1194 | net.rs:2634, 3763; crates/audio/src/echo.rs; crates/gate (clean, level); ui/settings.rs:905-970 | present | echo cancellation, noise removal (`clean`, RNNoise) and automatic level (`level`) are options in the settings |  |
| Chosen microphone, falls back to the default when it is gone | voice.svelte.ts:1195-1206 | net.rs:3882-3890, 3955-3965; crates/audio/src/devices.rs | present |  |  |
| "The microphone went away…" | voice.svelte.ts:758-766 | net.rs:4666-4690 (`native.device.*`) | present |  |  |
| Media errors in words (denied / no device / in use / other) | voice.svelte.ts:237-254 | net.rs:3759, 3883, 3889 (`voice.media.other`, `voice.media.noDevice`); 4660-4662 (`voice.err.*`) | present | denied / in use are not told apart, as there is no permission to refuse |  |
| Speaking: oneself by the gate, others by level; a muted person never shown speaking | voice.svelte.ts:1827-1863 | net.rs:4576-4640; ui/sidebar.rs:526-527, 956 | present |  |  |
| Tone: joined / someone joined | voice.svelte.ts:1060-1063, 1308-1311 | ui.rs:1675, 2706-2708, 2737; net.rs:335-350 | present |  |  |
| Tone: left / someone left / ended on purpose | voice.svelte.ts:424, 1018, 1064-1068 | ui.rs:1700, 2710-2712, 2738; net.rs:337 | present |  |  |
| Tone: someone starts sharing | voice.svelte.ts:1069-1072 | ui.rs:2702-2704; net.rs:338 | present |  |  |
| Tone: poke (knocks twice) | voice.svelte.ts:1884-1885; app.svelte.ts:512 | ui.rs:2598; net.rs:339 | present |  |  |
| Tones: mute, unmute (two dry knocks, falling and rising), deafen, undeafen (a long glide down and up) | tones.ts, voice.svelte.ts `cue`; made of data/tones.json | crates/audio/src/tones.rs, of the same file | present | the same samples, tested on both sides |  |
| Tones switch and their own volume | voice.svelte.ts:1871, 1901 | ui.rs:2746-2750 (`cue_volume`); ui/settings.rs | present |  |  |
| Window asks for attention when someone joins/leaves/shares (setting) | voice.svelte.ts:363, 1062-1071; app.svelte.ts:188, 385-392 | attention.rs:1-140 (X11 demands-attention, Wayland xdg-activation, Windows `FlashWindowEx`); ui.rs:2690-2730 (`attend`), 2598, 2620, 3909-3913 | present | verified: join, leave, stream, poke and DM each call `attend`; stops when the window is in front (`fronted`); settings ui/settings.rs:1539-1555 |  |
| Reasons voice ended on purpose (moved, channel deleted, kicked, timed out, no access) | voice.svelte.ts:50-59, 1010-1020 | net.rs:4376-4397 | present | as a note that stays until clicked |  |
| Faults in words (lost, setup, afresh, server, ended, connect failed) | voice.svelte.ts:65-71, 1021, 1172-1175 | net.rs:4383-4393, 4666 | present |  |  |
| Rejoins by itself after a fault | voice.svelte.ts:1209-1232 (once) | net.rs:4363-4368, 1591-1592 | present |  |  |
| Server connection lost: "Reconnecting", rejoined when it is back | voice.svelte.ts:1077-1106 | net.rs:1701; ui/sidebar.rs:755-761 | present |  |  |
| Not joined again by itself two minutes after the call was last up, by the clock on the wall, nor where the person is in a call on another device; both said | lifeline.ts; voice.svelte.ts (`stillThere`) | core/src/lifeline.rs; net.rs (`still_there`, `stay_out`, `ended_before`) | present | `voice.closed.away`, `voice.closed.elsewhere` |  |
| What is said of a call before is not taken for the one there is (feature `call`) | voice.svelte.ts (`isOther`) | core/src/voice.rs (`Mark`) | present | without the feature the core tells an answer by its lines; a browser cannot | |
| Server connection gave up (banned, removed): "Voice ended: {server} is no longer connected." | voice.svelte.ts:1082-1090 | net.rs:1733-1755, 7108 | present | `voice.closed.gaveUp` |  |
| Server removed from the list: call ends | voice.svelte.ts:1109-1111 | ui.rs:2847; net.rs:1854-1860 | present |  |  |
| Join or share refused: the server's words shown | voice.svelte.ts:1029-1044 | net.rs:4660-4662 (`join_notice`); ui.rs:1519-1522 | present |  |  |
| 20 s without media: "Voice could not connect, though text does…" | voice.svelte.ts:1172-1175 | net.rs:4383 | present |  |  |
| Not supported / needs HTTPS | voice.svelte.ts:1114-1121 | none | n/a | | |

### lib/voice.svelte.ts and lib/floor.ts: sharing a screen

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| `screen_start` {audio} / `screen_stop` | voice.svelte.ts:534, 575 | net.rs:2438-2465, 4074 | present |  |  |
| `screen_watch` {user, watch} | voice.svelte.ts:637 | net.rs:2643-2660; core/src/wire.rs | present |  |  |
| Quality from the settings (size, pictures a second, Mbit/s within the server's limit), applied to a running share | voice.svelte.ts:491-493, 703-712, 1389-1397, 1644-1676 | ui.rs:2790-2830, 1091-1103; net.rs:4056-4107 | present | settings page: other slice |  |
| Text (sharp) or game (smooth) | voice.svelte.ts:521, 1649, 1672 | ui.rs:2793-2830; rate.rs | present |  |  |
| Share for games held at two thirds of its size and 30 pictures when the connection is short, let go later | lib/floor.ts:13-99; voice.svelte.ts:1612-1628, 1663-1671 | rate.rs:7-9, 33-44, 65 | present |  |  |
| Codec: H.264 when the graphics card encodes, else VP8 | voice.svelte.ts:1459-1478 | crates/video/src/vaapi.rs, mf.rs, encode.rs, vp8.rs; net.rs:5255-5290 | present | H.264 first, on the card (VA-API, Media Foundation) or the processor; VP8 (on the processor) when a viewer needs it, see `screen_codecs` below. The item "the cost of watching a screen" is another session's |  |
| Share started again in a codec a viewer can show (`screen_codecs`) | voice.svelte.ts:986-1002, 1513-1566 | net.rs:4058 (`screen_codecs`), 4083 (`begin_share`: the codec of a new share), 5260 (the share's thread changes its encoder); crates/video/src/vp8.rs (`Vp8Encoder`); core/src/wire.rs:1371 | present | not started again: the same slots, a new encoder from a keyframe (see `screen_codecs` above). VP8 is encoded on the processor only, about 17 ms a picture of 720p, 39 of 1080p here (`RELEASE.md`) | |
| Sound of the screen: system/window sound in the browser, a virtual device on Linux, stereo at 128 kbit/s | voice.svelte.ts:72, 1399-1456, 1680-1689 | crates/share/src/sound_linux.rs; net.rs:4949-4951; crates/share/src/sound_windows.rs, process_loopback.rs | present | Windows too (WASAPI process loopback, 10 2004 and later) |  |
| "Shared without sound: this system cannot keep the call out of it." | voice.svelte.ts:1420-1428 | none | n/a | Electron on Windows only | |
| "The screen could not be shared." | voice.svelte.ts:535-536 | net.rs:4306-4310, 4528-4533 (`voice.share.failed`) | present |  |  |
| What was chosen is gone: say so, share nothing in its place | browser ends the track (voice.svelte.ts:525-527) | ui.rs:2775-2778 (`native.share.gone`) | present |  |  |
| The server ends our share: capture stops | voice.svelte.ts:1050-1053 | net.rs:4289-4310, 4703 | present |  |  |
| Share kept through an automatic rejoin | voice.svelte.ts:583-620 | net.rs:4009-4054, 3990 | present |  |  |
| Start / stop sharing by key | none | ui.rs:4042 (Ctrl+Shift+S) | present | native extra |  |
| Stop someone else's share (moderator) | none | none | present | neither has it; `voice_kick` only | |
| Join / leave, next voice channel, mute, deafen by key in the window | none in the window (global keys are the desktop shell's, app.svelte.ts:355-359) | ui.rs:4021-4024 (Ctrl+J, Ctrl+Shift+J, Ctrl+M, Ctrl+D) | present | native extra |  |

## Inventory: people, inbox/DMs, file browser, games, cases — Svelte client vs native client

Verified in code on branch `claude/native-inventory` (HEAD bb9ddb3, re-checked against the merged tree). Nothing was built or run.

Paths are abbreviated:

| Short | Path |
|---|---|
| `Mem` | client/src/components/Members.svelte |
| `PC` | client/src/components/PersonCard.svelte |
| `UC` | client/src/components/UserCard.svelte |
| `Av` | client/src/components/Avatar.svelte |
| `Pk` | client/src/components/Pokes.svelte |
| `ppl` | client/src/lib/people.svelte.ts |
| `Inb` | client/src/components/Inbox.svelte |
| `NDm` | client/src/components/NewDm.svelte |
| `FB` | client/src/components/FileBrowser.svelte |
| `GM` / `GP` / `GI` | client/src/components/GameMenu.svelte / GamePanel.svelte / GameInvite.svelte |
| `Dlg` | client/src/components/Dialogs.svelte |
| `srv` | client/src/lib/server.svelte.ts |
| `app` | client/src/lib/app.svelte.ts |
| `n/mem` | native/src/ui/members.rs |
| `n/dlg` | native/src/ui/dialogs.rs |
| `n/game` | native/src/ui/game.rs |
| `n/side` | native/src/ui/sidebar.rs |
| `n/chat` | native/src/ui/chat.rs |
| `n/parts` | native/src/ui/parts.rs |
| `n/inb` | native/src/ui/inbox.rs (bell, DM list, new DM) |
| `n/cases` | native/src/ui/cases.rs |
| `n/ui` | native/src/ui.rs |
| `n/net` | native/src/net.rs |
| `n/play` | native/src/play.rs |
| `n/att` | native/src/attention.rs |
| `n/list` | native/src/inbox.rs (the list itself) |

Status words: **present**, **partial**, **absent**, **in work** (another session is building it; the current state is still described, with "absent"/"partial" in brackets). Size: S (< ~50 lines, certain), M, L.

Things the brief asked about that the Svelte client itself does **not** have (so there is no row): a note on a person, key verification / fingerprint comparison (`lib/verify.ts` is only the Ed25519 check used for messages, pokes and games), nickname, "move to voice channel", copy name, member search or filter in the members list, per-person message statistics, archive inside `Inbox.svelte`/`NewDm.svelte` (archive is in Sidebar.svelte: `sidebar.dm.archive`, `srv:3422 setArchived` → `dm_archive`), file preview / grid view / multi-select / drag-to-move in the file browser.

### Members.svelte (members list)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| List of everyone on the server, in the right-hand pane | Mem:94-108, App.svelte:107 | native/src/ui/members.rs:140-304 | present | Native draws at most 500 per group (`MAX_SHOWN`, members.rs:33); web draws all | - |
| Sorting: role rank desc, then name, then key | Mem:21-25 | native/src/ui/members.rs:38-50 | present | Native compares lower-cased chars, web uses `localeCompare` (locale collation) | - |
| Group "Online" with heading | Mem:31, 95 (`people.group.online`) | native/src/ui/members.rs:176-185 | present | - | - |
| Group "Offline" with heading | Mem:32, 96 (`people.group.offline`) | native/src/ui/members.rs:176-186 | present | - | - |
| Group "Guests — N": members below `regular` on a server that has that role, folded at the bottom, online guests first | Mem:29-34, 97-107 (`people.group.guests`) | native/src/ui/members.rs:53-87, 188-196, 1335-1368 (test) | present | - | - |
| Guests fold: collapsed by default, chevron, state kept (`localStorage schatter.guestsOpen`), `aria-expanded` | Mem:35-51, 99-105 | native/src/ui/members.rs:175, 188-209 (`prefs.guests_open`, saved) | present | No `aria-expanded` (accessibility states are not in native) | - |
| Row: avatar 28 px, dimmed when offline | Mem:75 | native/src/ui/members.rs:255-265; native/src/ui/parts.rs:546-551 | present | - | - |
| Row: name, truncated; dimmer when offline; lit on hover/open | Mem:76, 172-180 | native/src/ui/members.rs:232-274 | present | - | - |
| Row: name tag (start of key, mono) under the name when someone else bears the same name; tooltip `people.sameName` | Mem:77-79; srv:822-838; protocol.ts:656 `sharedNames` | native/src/ui/members.rs:162, 275-280; native/src/ui/chat.rs:582-604 (`shared_of`), 3787-3794 (`name_tag`, `.help(people.sameName)`) | present | - | - |
| Row: group colour swatches, tooltip = group name | Mem:80-82 | native/src/ui/members.rs (`parts::swatch(..).help(group)`) | present | built with this inventory | |
| Row: "timed out" instead of role while a timeout runs | Mem:53, 83-84 (`people.timedOut`) | native/src/ui/members.rs:214, 225-231 | present | - | - |
| Row: role word only for roles above `regular` (moderator, admin, owner) | Mem:85-86 | native/src/ui/members.rs:227 (`m.role > Role::Regular`) | present | - | - |
| Speaking ring on the row's avatar | not in Mem (Avatar gets no `speaking` there) | native/src/ui/members.rs:213, 262 | present | Native extra | - |
| Hover (400 ms rest) opens the person card, unpinned; leaves 240 ms after the pointer | Mem:73; ppl:47-81, 152-157 | native/src/ui/card.rs:375 (`Rest`: one for the window, one wake at a time), 533 (`rest_due`), 585 (`rests`); members.rs:324 | present | the way between card and person keeps it open, as the web's bridge; a press inside keeps it; tests `ui::card::tests::a_card_opens_when_the_pointer_rests_and_goes_when_it_leaves`, look.rs `the_cards` | |
| Click opens the card pinned; click again closes | Mem:73; ppl:89-98 | native/src/ui/members.rs:285-296, 311-338 | present | Card floats beside the row (`CardAnchor::Key`, members.rs:698), as the web's | - |
| Right click / menu key / long press opens the person menu at the pointer | ppl:168-173 | native/src/ui/members.rs:297-299, 342-367 (`open_person_menu`) | present | No "menu key" / long press (touch) | - |
| Enter/Space on a focused row opens the card (row is a button, tab-reachable) | ppl:133-166 | native/src/ui/members.rs:242 (`.reachable()`, `native/src/ui/parts.rs:135-146`) | present | - | - |
| `aria-expanded`/`aria-haspopup` on the row | ppl:138-150, 183-187 | native/src/ui/members.rs (`expanded`, `has_popup(Dialog)`), sidebar.rs, members.rs (poke sender), chat.rs (authors), inbox.rs (`has_popup(Menu)`: the DM row and the inbox entry, where a press does something else) | present | Rune's `has_popup` reaches AccessKit; test `ui::card::tests::a_persons_row_says_that_it_opens_a_card` reads it from the tree | |
| Presence asked from the server when a card opens (`presence_get`) | PC:63-74; srv:3183 | native/src/ui/members.rs:318-337 | present | - | - |

### PersonCard.svelte — the card (with UserCard.svelte)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Where a card can be opened from: members list, message author name (click), author face, @mention in text, DM row (hover; menu on right click), voice occupant, poke avatar, inbox entry (hover), ephemeral author | Mem:73; Chat.svelte:776, 784; Rich.svelte:34; Sidebar.svelte:157, 487; Pk:51; Inb:91; Ephemeral.svelte:39, 45 | members list members.rs:285-324; message author and face native/src/ui/chat.rs (`card_from_chat`); @mention native/src/ui/rich.rs; voice occupant native/src/ui/sidebar.rs:626-657; screen viewers native/src/ui/screens.rs; poke avatar members.rs:1262-1296; DM row inbox.rs:345, inbox entry inbox.rs:780 (rest) | present | "Show card" in a person's menu opens the card beside the element the menu was opened on (`MenuKind::Member::anchor`, `members::menu_card_anchor`), a mention inside a message's text, which has no element, where the pointer was; the DM row and the inbox entry open the card on a rest and the person menu on a right click (a press opens the conversation or the entry), as on the web | |
| Card placement: beside the person (right, else left, else below/above), follows scroll/resize, arrow pointing at the person | PC:142-198, 476-483 | native/src/ui/members.rs (`anchored(.., Side::Right, ..)`), ui/card.rs:623 (`reach`), 676 (`dress_card`: the arrow, and the way for the pointer) | present | the side is chosen as `placeCard` chooses it (`card::card_side`: right, else left, else below), Rune turns below into above where there is no room below and keeps it inside the window's sides; the arrow points at the person's middle and keeps off the corners, as on the web; test `a_card_stands_beside_its_person_else_below` |  |
| Card header picture band: uploaded card picture, else worn skin, else the key's own pattern | UC:57-63; PC:361, 382-385 | native/src/ui/members.rs:447-454; native/src/ui/cases.rs:898-930 (`card_picture`) | present | - | - |
| Avatar 64 px in the card, speaking ring, dimmed when away | UC:65-67 | native/src/ui/members.rs:485-510 | present | - | - |
| Name; "(you)" suffix on one's own card | PC:378 (`people.nameYou`); UC:69 | native/src/ui/members.rs:460-468 | present | - | - |
| Name is selectable text | UC:69 (`selectable`) | native/src/ui/members.rs:537 (`selectable(true)`) | present | - | - |
| Short key `abcd·efgh` in mono | PC:379; UC:71; util.ts:130 | native/src/ui/members.rs:382-386, 475-481 | present | On purpose other than the web: sixteen hex signs in four groups (`parts::fingerprint`), since eight can be ground out; a button beside it copies the whole key and says so (`card-key-copy`), in both clients, and the whole key is its tooltip | - |
| Full key as tooltip on the short key | UC:71 `title={fullKey}` | native/src/ui/members.rs:480 (`.help(m.id)`) | present | - | - |
| Role word in the card (moderator/admin/owner) or "timed out" | PC:386; UC:72 | native/src/ui/members.rs:430-436, 482 | present | - | - |
| Group swatches in the card, tooltip = group name | PC:387; UC:73-75 | native/src/ui/members.rs:437-445, 483 | present | - | - |
| Status line: "In {channel}, sharing a screen" | PC:83 (`people.status.sharing`) | native/src/ui/members.rs:398-409 | present | - | - |
| Status line: "In {channel}, speaking" (only when in the same call) | PC:56-57, 84 (`people.status.speaking`) | native/src/ui/members.rs:391-397, 403-404 | present | - | - |
| Status line: "In {channel}" / "In a voice channel" (channel not visible) | PC:82, 85 (`people.status.inVoice`, `people.status.voice`) | native/src/ui/members.rs:405-412 | present | - | - |
| Status line: "No longer a member" | PC:87 (`people.status.gone`) | native/src/ui/members.rs:342 (`open_card_as`: of anyone a server's messages name), 479; person menu: show card and copy key only | present | the name is the former one, else the start of the key with "…"; look.rs `the_cards` | - |
| Status line: "Not connected" | PC:88 (`people.status.notConnected`) | native/src/ui/members.rs:413 | present | - | - |
| Status line: "Online" / "Idle for {time}" (idle ≥ 1 min, from fresh presence only) | PC:89-91 (`people.status.online`, `people.status.idle`) | native/src/ui/members.rs:414-428 | present | - | - |
| Live colour for the status line while in voice | UC:79, 153-155 | native/src/ui/members.rs:614 (`th.live`) | present | - | - |
| Button "Message" (opens/starts the DM; switches server; closes drawer). Shown if they are a member and server has `dm` | PC:298-306, 407-411 (`people.message`); srv:3365 (`dm_open`) | native/src/ui/members.rs:544-554, 1237-1265 | present | - | - |
| Button "Poke" (only if online and server has `poke`), toggles a text field | PC:412-422 (`people.poke`) | native/src/ui/members.rs:555-570 | present | The button says it is open (`expanded`) while the line for why is | - |
| Poke field: placeholder "Say why (optional)", maxlength 100, autofocus, Enter sends, "Poke" send button | PC:438-458 (`people.poke.placeholder`, `people.poke.send`); protocol.ts:601 | native/src/ui/members.rs:619-646 (`MAX_POKE_TEXT`) | present | On purpose other than the web: the send button says "Send" (`native.poke.send`), not a second "Poke" | - |
| Poke request: signed `poke` frame `{to,id,ts,text,sig}`; line trimmed, cut, refused locally if it has control/bidi characters (`people.poke.badText`) | srv:3382-3397 | native/src/ui/members.rs:1106-1129; native/src/ui.rs:248 (`poke_line`), 2521; core/src/session.rs:458-466 | present | - | - |
| Notice "You poked {name}." on `poked` | srv:1140-1143 (`people.poke.sent`) | native/src/ui.rs:2080 | present | - | - |
| Notice "Could not poke {name}: {reason}" on error | srv:1447 (`people.poke.failed`) | native/src/ui.rs:2513 | present | - | - |
| Own card: button "Edit profile" → settings, profile tab | PC:395-397 (`people.editProfile`) | native/src/ui/members.rs:516-525 | present | - | - |
| Own card: button "Collection" with count of waiting cases (if `cases_switch`) | PC:398-405 (`people.collection`, `cases.waiting`) | native/src/ui/members.rs:526-542; native/src/ui/cases.rs:698-706 | present | - | - |
| "More about {name}" (⋯) button opens the menu from the card | PC:315-319, 424-435 (`people.more`) | native/src/ui/members.rs:572-605 | present | Says it opens a menu and whether it is open (`has_popup`, `expanded`); at the right end also when no button stands before it | - |
| Per-person volume slider (0–MAX_VOLUME %, step 5) in the card while in the same call; label "{name}: {percent} %" | PC:459-473 (`sidebar.volume.label`) | native/src/ui/members.rs:648-668, 707-723 | present | - | - |
| Card closes on Escape (menu first, then card), focus returns to the opener | PC:263-276 | ui.rs (`cancel`: the card's anchor has the keys back; `poll`: a kept card has them as it opens) | present | | - |
| Card closes on a press elsewhere; a press inside pins it | PC:250-260 | native/src/ui/members.rs:678-694 (`on_any_press`) | present | - | - |
| Card/menu close when a dialog opens or the server disconnects/is removed | PC:133-137 | native/src/ui.rs (`close_person_of`, from `Update::Status` and `remove_server`) | present | built with this inventory | |
| Card label for screen readers "Card of {name}" | PC:365 (`people.card.label`) | native/src/ui/members.rs:671-672 | present | - | - |

### PersonCard.svelte — the menu (right click, or ⋯ in the card)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| "Show card" (first entry when the menu was opened by right click) | PC:321-325, 529-531 (`people.showCard`) | native/src/ui/members.rs:755-764 | present | Opens the card where the menu was | - |
| "Copy identity key" → clipboard; entry text turns to "Copied" | PC:327-329, 532-534 (`people.copyIdentity`, `common.copied`) | native/src/ui/members.rs:765-776 | present | The menu stays open and the entry says "Copied", as on the web | - |
| "Connection details" expander (chevron), only if server has `presence` and they are a member | PC:535-539 (`people.connection`) | native/src/ui/members.rs:777-793 | present | - | - |
| Presence re-asked every 4 s while details are open | PC:106-116 | native/src/ui.rs:2941-2955 | present | - | - |
| Fact: "Connected for" {span} | PC:551-555 (`people.connectedFor`) | native/src/ui/members.rs:800-805 | present | - | - |
| Fact: "Idle for" {span} / "active now" | PC:556-559 (`people.idleFor`, `people.activeNow`) | native/src/ui/members.rs:806-814 | present | - | - |
| Fact: "Connected: no" when offline | PC:561-564 | native/src/ui/members.rs:816 | present | - | - |
| Fact: "Member since" {day}, full date as tooltip | PC:566-569 (`people.memberSince`) | native/src/ui/members.rs:894 (`time::full`), 1372 (`fact_table_with`) | present | - | - |
| Fact: "Devices" {n} (when online) | PC:570-575 (`people.devices`) | native/src/ui/members.rs:819-821 | present | - | - |
| Section headings "Connection" / "Voice" inside the facts | PC:547-549, 578 (`people.facts.connection`, `people.facts.voice`) | native/src/ui/members.rs:833-835, 845 | present | "Connection" heading only when voice facts follow, as the web | - |
| Fact: "In voice for" {span} | PC:580-583 | native/src/ui/members.rs:848-851 | present | - | - |
| Fact: "Ping" {ms} / – | PC:584-587 | native/src/ui/members.rs:852-857 | present | - | - |
| Fact: "Packet loss" ↑ {up} ↓ {down} in one line, tooltips "Sending"/"Receiving", full name as tooltip | PC:588-591, 499-510 | native/src/ui/members.rs:838-843, 858-861 | present | One line as the web; no tooltips on the arrows | - |
| Fact: "Data rate" ↑/↓ per second | PC:592-595 | native/src/ui/members.rs:862-868 | present | - | - |
| Fact: "Total" ↑/↓ bytes | PC:596-599 | native/src/ui/members.rs:869-875 | present | - | - |
| "Block" / "Unblock" (server has `dm`, not self) → `block {user,on}` | PC:606-611; srv:3428 | native/src/ui/members.rs:882-905 | present | - | - |
| "Mute direct messages" / "Unmute direct messages" (a conversation with them exists, server has `read`) → `notify_set` `none` / `null` for it | PersonCard.svelte (`member-dm-mute`) | native/src/ui/members.rs (`card-dm-mute`) | present | - | - |
| "Make admin" (I am owner, not self, they are not admin) → action `role` | PC:612-615; srv:3259 | native/src/ui/members.rs:906-937 | present | - | - |
| "Remove admin" → role `regular` where the server has that role, else `member` | PC:616-619 | native/src/ui/members.rs:110-111 (`demoted`), 921-925 | present | - | - |
| "Make member" / "Remove member" (regular ↔ guest): server has `regular`, I am mod or above, they are below me and at most regular | PC:621-631 (`people.makeRegular`, `people.removeRegular`) | native/src/ui/members.rs:118-127 (`regular_step`), 938-963 | present | - | - |
| "Make moderator" (I am owner/admin, server has `mod`, they are guest/member below me) | PC:632-636 | native/src/ui/members.rs:964-995 | present | - | - |
| "Remove moderator" → `regular` where available, else `member` | PC:637-641 | native/src/ui/members.rs:983 (`demoted(regular)`) | present | - | - |
| "Groups" heading + a checkbox per group (owner/admin, when groups exist) → action `group_member`; checkbox settles back if the server refuses | PC:643-659; srv:3467; util.ts `settle` | native/src/ui/members.rs:996-1024 | present | Native additionally requires feature `acl`; shows at most 64 groups; checkbox simply follows server state | - |
| "Give cases…" (owner, `cases_switch`, cases on) → gift dialog | PC:660-664 (`people.giveCases`) | native/src/ui/members.rs:1025-1028; native/src/ui/cases.rs:932-992, 1117-1250 | present | - | - |
| "Mute in voice" / "Allow to speak again" (they are in voice and I outrank them) → action `voice_mute` | PC:665-670; srv:3309 | native/src/ui/members.rs:1029-1055 | present | Both clients offer moderation to anyone who outranks (web `canModerate` is `rank >= 1`, srv:697-699; native `me.role > m.role`, members.rs:747) | - |
| "Disconnect from voice" → action `voice_kick` | PC:671-673; srv:3313 | native/src/ui/members.rs:1056-1062 | present | - | - |
| "End timeout" (while timed out) → action `timeout {until:null}` | PC:675-678; srv:3286 | native/src/ui/members.rs:1064-1082 | present | - | - |
| "Time out…" → moderate dialog | PC:679-683 | native/src/ui/members.rs:1083-1098 | present | - | - |
| "Kick from server…" (danger) → moderate dialog | PC:684-686 | native/src/ui/members.rs:1083-1098 | present | - | - |
| "Ban…" (danger) → moderate dialog | PC:687-689 | native/src/ui/members.rs:1083-1098 | present | - | - |
| Menu keyboard: ↑ ↓ Home End walk the entries, first entry focused on open | PC:241-243, 279-288 | native/src/ui/parts.rs:262-289 (`menu_item`: `role menuitem`, focusable, `focus_fill`); native/src/ui.rs:3783-3789 (`focus_when_shown("menu")`); RELEASE.md "The keyboard" | present | Up/Down/Home/End are Rune's menu handling, not in this repository; not run | - |
| Menu placement at the pointer / under the anchor, kept inside the window, max 288 px wide, scrolls | PC:200-214, 804-808 | native/src/ui/dialogs.rs:1177-1260 (`menu_view`) | present | - | - |

### Moderate dialog (Dialogs.svelte, reached only from the person menu)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Titles "Time out / Kick / Ban {name}" and lead text | Dlg:509-527 | native/src/ui/dialogs.rs:2061-2083 | present | - | - |
| Ban: hint "joined via invite (by {name})" from `member_info` | Dlg:52-57, 528-534 | native/src/ui/dialogs.rs:189, 1152, 2084-2086 | present | - | - |
| Timeout durations: 10 min, 1 h (default), 1 day, 1 week, 4 weeks | Dlg:536-546 | native/src/ui/dialogs.rs:2088-2094, 2103-2116 | present | Segments instead of a select | - |
| Ban durations: until lifted (default), 1 h, 1 day, 1 week | Dlg:539-544 | native/src/ui/dialogs.rs:2095-2100 | present | - | - |
| Ban: purge messages (nothing / hour / day / week / all) | Dlg:548-558 | native/src/ui/dialogs.rs:2117-2136 | present | - | - |
| Ban: checkbox "block address" | Dlg:559-562 | native/src/ui/dialogs.rs:2137-2149 | present | - | - |
| Reason field, max length = server limit `reason`, autofocus | Dlg:564-574 | native/src/ui/dialogs.rs (`reason_limit`), core/src/wire.rs (`Limits::reason`) | present | The server's `limits.reason`, 200 where it says none, and at most 256 whatever it says | |
| Cancel button | Dlg:576 | native/src/ui/dialogs.rs:2170-2173 | present | - | - |
| Submit (danger) → action `timeout` / `kick` / `ban {until,reason,purge,block_addr}` | Dlg:577-584; srv:3286-3302 | native/src/ui/dialogs.rs:2174-2213 | present | Web also re-asks `bans_get` after a ban (srv:3301); native does so only inside the Moderation dialog | - |

### Avatar.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Picture if there is one; falls back if it fails to load | Av:54-55 | native/src/ui/parts.rs:553-555 | present | - | - |
| Face (`*_*`) from the key when there is no picture and faces are on | Av:26, 56-57 | native/src/ui/parts.rs:556-565; native/src/ui/theme.rs:895 | present | - | - |
| Initials when faces are off (setting) | Av:58-59 | native/src/ui/parts.rs:561-563, 605; native/src/ui/settings.rs | present | - | - |
| Mouth moves every 130 ms while speaking | Av:27-36 | native/src/ui/theme.rs:895-906 | present | - | - |
| "Less motion" setting stops the moving mouth | Av:29 (`lessMotion`) | native/src/ui/parts.rs:560 (`face.speaking && !th.still`); native/src/ui.rs:1104, 1498; native/src/ui/settings.rs:1901-1907 | present | - | - |
| Background colour from the key (hue 20–200) | Av:39 | native/src/ui/parts.rs:559 (`person(face.user)`); native/src/ui/theme.rs:837 | present | - | - |
| Speaking ring in the accent | Av:94-96 | native/src/ui/parts.rs:571-579 | present | - | - |
| Dimmed (0.45) when away | Av:98-100 | native/src/ui/parts.rs:549-551 | present | - | - |

### Pokes.svelte (and the poke hooks)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Poke notices pinned top-centre, over everything, from every server | Pk:9, 48-71, 76-86 | native/src/ui/members.rs:1133-1233; native/src/ui.rs:3695 | present | - | - |
| Title "{name} pokes you" / "… on {server}" when several servers | Pk:55-59 | native/src/ui/members.rs:1154-1161 | present | - | - |
| The poke's line, as plain text | Pk:60-62 | native/src/ui/members.rs:1168-1171 | present | - | - |
| Sender avatar; it is a person (hover/click opens their card, right click the menu) | Pk:51-53 | native/src/ui/members.rs:1262-1296 | present | rest, press and right click | - |
| "Dismiss" button; also marks the inbox entry read | Pk:64-69 (`sidebar.dismiss`) | native/src/ui/members.rs:1208-1222 (`inbox.mark_read(poke_key)`) | present | - | - |
| At most 4 kept per server; ids seen kept (200) so a repeat does not ring | srv:360-364, 3403-3416 | native/src/ui.rs:327-352 (`take_poke`) | present | Native also draws at most 8 in all (members.rs:1147) | - |
| Incoming poke checked: signature by sender for me, length, characters, not from a blocked person | srv:3403-3411 | core/src/session.rs:1153-1157; native/src/ui.rs:327-352 | present | - | - |
| Sound cue "poke" | app:512 | native/src/ui.rs:2597, 2740; native/src/net.rs (`Tone::Poke`) | present | Native rings at most every 2 s (`POKE_RING_EVERY`) | - |
| Desktop notification "{name} pokes you · {server}", body = line or "Someone wants your attention." (when notifications on and window not focused); click focuses and selects the server | app:524-535 | native/src/ui.rs:2599-2619 | present | - | - |
| Taskbar/window attention (flash/blink) per the attention setting | app:385-392, 513 | native/src/ui.rs:2598 (`attend(Trigger::Poke)`), 2721-2728; native/src/attention.rs (`should_blink`, `flash`), ui.rs:3913 (off when in front) | present | - | - |
| Poke added to the inbox list | app:514-524 | native/src/ui.rs:2062 (`Kind::Poke`); native/src/inbox.rs:104 | present | - | - |
| Case news notice ("N cases came", Show / Dismiss) | Pk:12-17, 22-47 | native/src/ui/cases.rs:1022-1080; drawn at native/src/ui/members.rs:1138 | present | - | - |

### Inbox.svelte, inbox.ts, inbox.svelte.ts (the bell)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Bell button in the channel header, tooltip "Notifications" | Inb:50-64; Chat.svelte:716 | native/src/ui/inbox.rs:563-621 | present | - | - |
| Unread count badge on the bell (99+) | Inb:61-63 | native/src/ui/inbox.rs:613-619 (`parts::count`) | present | - | - |
| Panel "Notifications" (popover, closes on outside press/Escape) | Inb:66-73 | native/src/ui/inbox.rs:574-580, 624-677 | present | - | - |
| "Mark all as read" (disabled when none unread): marks entries and tells the server each mentioned/DM channel is read | Inb:76-78; app:500-507 | native/src/ui/inbox.rs:636-639, 806-855 | present | - | - |
| "Clear" (disabled when empty) | Inb:79-81; inbox.svelte.ts:62 | native/src/ui/inbox.rs:640-645; native/src/inbox.rs:329 | present | - | - |
| Empty text "Nothing yet. Mentions, direct messages, pokes and reactions…" | Inb:83-84 | native/src/ui/inbox.rs:662-669 | present | - | - |
| Entry kinds: mention, direct message, poke, reaction to my message (with emoji) | Inb:17-22, 94; inbox.ts:8 | native/src/ui/inbox.rs:687-695; native/src/inbox.rs (`Kind`); reactions native/src/ui/inbox.rs:875-930 | present | - | - |
| Entry: avatar, "{name} mentioned you / wrote to you / poked you / reacted with {emoji}" | Inb:92-94 | native/src/ui/inbox.rs:683-695, 745-755 | present | - | - |
| Entry: where ("#channel · server", "a direct message · server", "on server") and when (time today, else day+time) | Inb:26-41, 95 | native/src/ui/inbox.rs:696-719 | present | native: "Direct message · server" (`native.inbox.inDm`): the web takes the words of a notification, which go on from "in" | - |
| Entry: snippet (140 chars, one line) | Inb:96; inbox.ts:34, 52-56 | native/src/ui/inbox.rs:732-734; native/src/inbox.rs:20 (`SNIPPET`), 114 | present | Drawn over at most two lines | - |
| Entry: unread dot | Inb:98 | native/src/ui/inbox.rs:758-764 | present | - | - |
| Click an entry: marks it read, switches server, jumps to the message | Inb:43-46; app:487-496 | native/src/ui/inbox.rs:770-801 | present | - | - |
| Hover an entry opens the sender's card; right click their menu | Inb:91 | native/src/ui/inbox.rs:780 (`card::rests`) | present | - | |
| Entries kept per identity in storage (100 max, fair between servers), validated on load | inbox.svelte.ts:14-29, 66-70; inbox.ts:32, 65-79, 135-147 | native/src/inbox.rs:18-100, 155-230; native/src/store.rs (`save_inbox`); native/src/ui/inbox.rs:858-864 | present | - | - |
| Mention/DM entries read when their channel is read | inbox.svelte.ts:41-43; app:156 | native/src/inbox.rs:299 (`channel_read`) | present | - | - |
| Reaction taken back removes its entry; deleted message removes its entries; removed server removes its entries | inbox.svelte.ts:36-38, 54-60; app:157, 450, 716 | native/src/inbox.rs:287 (`take_back`), 314 (`gone`), 324 (`forget_server`); native/src/ui.rs:2570-2572, 2852 | present | - | - |

### NewDm.svelte and direct messages

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| "New direct message" dialog, opened by the + in the DM section | NDm:44; Sidebar.svelte:200; Dlg:502-503 | native/src/ui/inbox.rs:372-402, 422-530 (`Dialog::NewDm`) | present | - | - |
| Search field "Find a member" (max 64, autofocus), filters by name, case-insensitive | NDm:46-54, 21 | native/src/ui/inbox.rs:424, 504-528 | present | - | - |
| List: everyone on every connected server with `dm`, except oneself and people who left; online first, then by name; server name headings when several servers | NDm:15-27, 57-66 | native/src/ui/inbox.rs:425-456 | present | Native keeps at most 200 per server | - |
| Row: avatar (dim when offline) and name | NDm:62-65 | native/src/ui/inbox.rs:457-486 | present | - | - |
| Enter picks the first match | NDm:36-41 | native/src/ui/inbox.rs:526, 533-558 | present | - | - |
| "Nobody found." | NDm:67-69 (`sidebar.dm.nobody`) | native/src/ui/inbox.rs:494-500 | present | - | - |
| Picking opens the conversation: existing DM selected, else `dm_open {user}` | NDm:29-34; srv:3365-3373 | native/src/ui/inbox.rs:487-490; native/src/ui/members.rs:1237-1265 (`open_dm`) | present | - | - |
| Who may start a DM: anyone to anyone where the server has `dm`; the peer's `dm_policy` and blocks are the server's to enforce (error shown as notice) | NDm:19; srv:3428-3433 | native/src/ui/members.rs:544; native/src/ui/inbox.rs:428; native/src/ui/dialogs.rs (`DmPolicy`) | present | - | - |
| DM list in the sidebar with unread mark (context for this slice; the list is Sidebar.svelte) | Sidebar.svelte:150-200 | native/src/ui/inbox.rs:166-368 (all servers, per-server heads, folds, mention counts, unread dot) | present | right click opens the person menu; a rest the card | |
| Archive / unarchive a conversation (`dm_archive {channel,on,seq}`) | Sidebar.svelte (`sidebar.dm.archive*`); srv:3422-3425 | native/src/ui/inbox.rs:147-161, 204-206, 338-364; `Request::DmArchive` in core/src/wire.rs | present | - | - |

### FileBrowser.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Entry: server menu "Files" (when any channel is managed) | Sidebar.svelte:234 | native/src/ui/sidebar.rs:1029 | present | - | - |
| Entry: Files in a channel's menu (opens at that channel) | Sidebar.svelte (`channel-menu`) | ui/sidebar.rs (`channel_menu`) | present | - | - |
| Title "Files" / "Files, {used} of {quota}" (GB with one decimal above 1e9) | FB:208-213 | native/src/ui/dialogs.rs:3124-3133; native/src/ui/chat.rs:3819 (`size_gb`) | present | - | - |
| Channel tree: every non-DM channel with chat where I hold `manage_messages` (text and voice-with-chat), icon hash/lock/speaker | FB:15, 255-259; srv:683-686 | native/src/ui/dialogs.rs:3135-3141, 3185-3195 (`has_chat`, speaker/lock/hash) | present | - | - |
| Opens at the channel asked for, else the channel in view, else the first managed | FB:17-20 | native/src/ui/dialogs.rs:1026-1051 (`open_files`) | present | - | - |
| Folder tree under the open channel, indented by depth, root shown as "/" | FB:59, 260-272 | native/src/ui/dialogs.rs:3145-3156, 3227-3257 | present | - | - |
| Click a channel: lists it (`files_list {channel}`), goes to "/" | FB:46-48, 92-96; srv:2691 | native/src/ui/dialogs.rs:3208-3225 | present | - | - |
| All channels: the files of every channel in one list, with the channel each is in (admins, feature `files_all`; `files_list {channel: ""}`), searched by name | FB:19, 280; srv:694 | native/src/ui/dialogs.rs (`FileBrowser`, `all`); ui.rs (`all_files`) | present | - | - |
| Path line "#channel /folder" | FB:279 | native/src/ui/dialogs.rs:3429-3441 | present | - | - |
| Table columns Name, Size, Date, From | FB:294-299, 312-317 | native/src/ui/dialogs.rs:3273-3319, 3397-3424 | present | native: the heads all small and faint, and only over rows; folders, files and uploads have an icon of 16 (a folder icon drawn here, `build.rs`) | - |
| File name tooltip with the whole name | FB:314 | native/src/ui/dialogs.rs:3399-3402 (`.help(cut(&e.name,255))`) | present | - | - |
| Sort by name / size / date / uploader by clicking the column head | FB:25-27, 64-74, 295-298 | native/src/ui/dialogs.rs:3259-3269, 3286-3306 | present | - | - |
| Sort direction toggles on a second click, ▲/▼ shown | FB:78-81, 206 | native/src/ui/dialogs.rs:342, 3270-3272, 3287-3304 | present | native: a small chevron, up or down, for the web's ▲/▼ | - |
| Sub-folders listed first ("▸ name"), click opens | FB:62, 301-305 | native/src/ui/dialogs.rs:3320-3364 | present | native: with a folder icon for the web's "▸" | - |
| "No files here." / "This folder is empty. It disappears when you leave it…" | FB:76, 289-291, 323 | native/src/ui/dialogs.rs:3426-3428, 3477-3479 | present | native: a folder made here and empty says only `files.emptyFolder`, once | - |
| "New folder" button → prompt "Name, inside {folder}", OK/Cancel, error `files.badFolder`; the folder lives only in the dialog until a file is put in, and is dropped when left empty | FB:22-23, 84-90, 122-131, 238-250, 285 | native/src/ui/dialogs.rs:3454-3464, 821-910, 912-1000, 381-406 | present | Prompt is an inline panel, not a modal | - |
| Upload button (only if the server takes uploads and I hold `attach`) → file picker, multiple | FB:53, 280-286, 193-198 | native/src/ui/dialogs.rs:3157-3161, 3442-3453, 1008-1024 | present | - | - |
| Drag and drop files onto the list uploads them into the open folder | FB:200-204, 277 | native/src/ui/dialogs.rs:3481-3487, 3579-3592 (`files_dropped`) | present | - | - |
| Upload progress rows "{name} … NN%" | FB:38-43, 306-311 | native/src/ui/dialogs.rs:3365-3382 | present | - | - |
| Upload goes into the open folder: one message per batch of `files_per_msg` with `dir` | FB:155-191 | native/src/ui/chat.rs:2104-2144 (`upload_into`), 2148-2210 (`folder_uploads_done`) | present | Native caps 50 queued at once (`chat.filesMost`) | - |
| Upload notices: "{name} is empty.", "{name} is larger than the {max} this server takes.", "That file is already attached.", "The upload failed.", "The message could not be sent." | FB:163-164, 175, 178, 188 (`files.fileEmpty`, `files.tooLarge`, `files.duplicate`, `files.uploadFailed`, `files.sendFailed`) | only `files.duplicate` (native/src/ui/chat.rs:2176); failures as "{name}: {why}" from the network thread (chat.rs:2178) | present | the folder upload refuses an empty or too large file as the composer does (`file_refusal`); the other words are the failures from the network thread | |
| Notice shown inside the dialog | FB:288 | native/src/ui/dialogs.rs (`dlg-files-notice`, `parts::status_text`) | present | under the bar, a `status` read out when it comes; test `a_notice_in_a_dialog_is_a_status` | |
| Row "⋯" menu per file ("Actions for {name}") | FB:98-106, 319, 329-344 | native/src/ui/dialogs.rs:3406-3420, 3496-3570 | present | - | - |
| Download (saves under the file's name) | FB:334 (`files.download`) | native/src/ui/dialogs.rs:3510-3516; native/src/ui/rich.rs (save dialog, default ~/Downloads) | present | - | - |
| Rename → prompt prefilled with the name; error `files.badName`; action `file_move` (same folder, new name) | FB:111, 119-121, 336; srv:2708 | native/src/ui/dialogs.rs:3519-3526, 846-858 | present | - | - |
| Move to… → list of folders (current disabled) + "New folder…" → action `file_move` | FB:136-139, 216-227, 337 | native/src/ui/dialogs.rs:3527-3533, 929-965 | present | native: folders with a folder icon (the web's have a file's); the folder the file is in is a disabled entry in the faint colour; "New folder…" from here asks "Move {name} to a new folder", "Folder name, inside {folder}" (`native.files.*`); OK and Cancel of the question are buttons of the usual size | - |
| Show in chat → closes, jumps to the carrying message | FB:146-153, 339 (`files.showInChat`) | native/src/ui/dialogs.rs:3542 | present | - | - |
| Delete → confirm "Delete {name}" + hint → action `file_delete` | FB:141-144, 228-236, 341; srv:2713 | native/src/ui/dialogs.rs:3550-3565, 600-602 (`Then::DeleteFile`) | present | - | - |
| Who may rename/move/delete: own files; files of someone ranked below; and a guest may act on other guests' files (`mine < 1 && theirs === 0`); a former member counts lowest | FB:331; srv:689-695 | native/src/ui/dialogs.rs:509-512 (`may_act_on_file`), 3386-3390 | present | - | - |
| List kept current: re-listed after a file message, a file change, a delete | srv:2703-2706 (`refreshFiles`) | native/src/ui/dialogs.rs:1130-1150 | present | - | - |
| Lists forgotten when the dialog closes | FB:49; srv:2697 | dialog state dropped with the dialog | present | - | - |
| Validation rules: file name 1–255 bytes, no slashes; folder ≤ 8 levels of ≤ 64 bytes | lib/files.ts; FB:120-126 | native/src/ui/dialogs.rs:408-440 | present | - | - |
| Limits: none on rows in web; native draws ≤ 2000 files, ≤ 500 folders, ≤ 200 channels, keeps ≤ 10 000 entries | - | native/src/ui/dialogs.rs:477, 3139, 3385 | present | - | - |

### GameMenu.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| "Games" button (gamepad) in the channel header, tooltip `games.menu`; not on voice channels | GM:60-73; Chat.svelte:717 | native/src/ui/game.rs:344-384; native/src/ui/chat.rs:2295, 2363-2364 (hidden on a voice channel) | present | - | - |
| Button in the accent while the menu is open or a game is on | GM:62-63, 176-179 | native/src/ui/game.rs:350, 365 | present | - | - |
| Button in the accent while waiting at a table (no game yet) | GM:63 (`app.waitingAtTable`) | native/src/ui/game.rs:350 (`self.waiting.is_some()`) | present | - | - |
| Waiting state: game name, "At your table: {here} of {seats} are here. Waiting for the others to join…", "Leave the table" | GM:76-81 (`games.waitingJoin`, `games.leave`); app:969-973 | native/src/ui/game.rs:405-421 | present | - | - |
| Game on: heading = game name | GM:83 | native/src/ui/game.rs:425 | present | - | - |
| Game on: "Turn the game's sounds off/on" | GM:84-86 | native/src/ui/game.rs:428-437 | present | - | - |
| Game on: "Close the game" | GM:87-89 | native/src/ui/game.rs:438-441 | present | - | - |
| No game: heading "Games" | GM:91 | native/src/ui/game.rs:444 | present | - | - |
| Tables off: hint "Games with others are switched off on this server." | GM:92-94 (`games.off`) | native/src/ui/game.rs:458 | present | - | - |
| Tables off: "Switch tables on" for owner/admin where `table_switch` → action `tables {on:true}` | GM:95-99; srv:3327-3334 | native/src/ui/game.rs:449-466 | present | - | - |
| "Join the newest invitation here: {game}" (signed, not mine, a game I have, not at that table) | GM:27-40, 100-110 | native/src/ui/game.rs:272-281, 468-476 | present | - | - |
| One row per game: name + seats ("2 players" / "2 to 8 players"), radio-like pick | GM:44-47, 112-124 | native/src/ui/game.rs:477-530 | present | - | - |
| Picked game: description (`games.about.<id>`) | GM:127 | native/src/ui/game.rs:534 | present | - | - |
| Picked game: players stepper − n + (disabled at the bounds, tooltips "One player fewer/more") | GM:128-150 | native/src/ui/game.rs:535-590 (`may`, `disabled`, `opacity(0.4)`) | present | - | - |
| Picked game: "Invite this channel" (only with tables) → `table_join`, then a signed message with the invitation in `meta` | GM:151-155; app:921-946 | native/src/ui/game.rs:592-598, 219-244; native/src/net.rs:2568-2610 | present | - | - |
| Picked game: "Play at this window" (hot seat) | GM:156-158; app:888-918 | native/src/ui/game.rs:599-604, 122-141 | present | - | - |
| Invitation text "{name} invites you to a game of {game} ({seats} players)…" in the user's language | app:940 (`games.invitationText`) | native/src/play.rs:352 | present | - | - |
| Notices when inviting/joining fails: "Games … switched off", "not connected" (localized) | app:923-925, 932-934, 956 (`games.off`, `core.conn.notConnected`) | native/src/ui/game.rs:231 (`native.game.off`); native/src/net.rs (`table_refusal`: `core.conn.notConnected`, or the server's own words; `native.game.notATable`) | present | A refusal is the server's own words, and what could not go out is "Not connected", both in the window's language; no "Not joined:" in English any more |  |
| Menu closes on outside press / Escape | GM:75 (`dismissable`) | native/src/ui/dialogs.rs:1177-1260; native/src/ui.rs:4571 | present | - | - |
| Seats and pick remembered for the session | app:92-93 | native/src/ui/game.rs:110-121 (`game_pick`, `game_seats`) | present | - | - |

### GameInvite.svelte (under a message)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Shown only for a message its author signed, not pending, whose invitation names this channel | GI:12; lib/game/invitation.ts:36-75 | native/src/ui/game.rs:44-49; native/src/play.rs:387 (`Invitation::read_in`) | present | - | - |
| "Join the game" button → `table_join {id,channel}` | GI:36-43; app:950-960; srv:1638 | native/src/ui/game.rs:245-271, 834-852; native/src/net.rs:2700-2730 | present | - | - |
| Note "Games are switched off on this server." | GI:23 | native/src/ui/game.rs:51-52 | present | - | - |
| Note "This version of Schatter does not have that game." | GI:24 | native/src/ui/game.rs:53-54 (`native.game.noteMissing`) | present | - | - |
| Note "Your invitation." | GI:25 | native/src/ui/game.rs:55-56 | present | - | - |
| Note "You are at this table." | GI:26; app:976-978 (true also while waiting) | native/src/ui/game.rs:57-65 (also while `waiting`) | present | - | - |

### Commands.svelte, lib/commands.ts and what else shows a bot

Added on 2026-12-24, after the counts at the top were taken.

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| A bot is a robot everywhere: square eyes by its key, an antenna, a mouth that moves while it speaks | Avatar.svelte; util.ts (`botEyes`) | ui/parts.rs (`robot`), ui/theme.rs (`bot_eyes`) | present | - | - |
| "bot" by the name in the chat, in the members list and on the card | Chat.svelte, Members.svelte, UserCard.svelte | ui/chat.rs (`bot_tag`), ui/members.rs | present | - | - |
| "Mark as a bot" / "Not a bot" in a person's menu; the log's sentences | PersonCard.svelte, Moderation.svelte | ui/members.rs (`card-bot`), ui/dialogs.rs | present | - | - |
| Commands under a bot's signed message; a press sends exactly that, a double click once | Commands.svelte | ui/commands.rs (`under`, `say_command`) | present | - | - |
| Commands listed while a `/` is typed; a press writes, does not send | Chat.svelte (`listed`), commands.ts (`commandsFor`) | ui/commands.rs (`command_line`, `for_draft`) | present | - | - |

### GamePanel.svelte and lib/game/*

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Panel above the messages, as wide as the channel, at most 72 % of the window height less 96 | GP:25-31; Chat.svelte:736 | native/src/ui/game.rs:614-628 | present | - | - |
| Title: "{game}: {n} players at this window" / "{game} with {names}" / "Watching {game}: {names}" | GP:142-148 | native/src/ui/game.rs:627-680 | present | - | - |
| "Sound on / Sound off" toggle in the panel | GP:183-185 | native/src/ui/game.rs:684-686, 283-292 | present | on purpose: quiet in both states, a speaker icon by its state and the toggle's pressed state, the action said to the pointer (the web's turns filled when off) | - |
| "Close" button (leaves the table: `table_leave`) | GP:186; app:1041-1054; srv:1643 | native/src/ui/game.rs:142-160; native/src/net.rs:2610 (`Cmd::LeaveTable`) | present | - | - |
| Status line: starting / your turn + keys / player N + keys / moving / waiting; end text in accent | GP:150-159, 204 | native/src/ui/game.rs:645-690 | present | - | - |
| Pointer move / down / up in game units; pointer captured while pressed | GP:65-75, 194-200 | native/src/ui/game.rs:702-724 | present | - | - |
| Wheel: one step per notch, one per 40 px of smooth scroll, ±10 at most | GP:77-90 | native/src/ui/game.rs:725-735; native/src/play.rs:208 (`wheel`) | present | - | - |
| Keys: arrows, space, Enter, Escape, letters and digits; not with Ctrl/Alt/Meta | GP:92-115 | native/src/ui/game.rs:751-769; native/src/play.rs:251 (`key`) | present | - | - |
| Key-up reported; keys released when focus leaves | GP:118-130 | native/src/ui/game.rs:739-750, 770-790 | present | - | - |
| Panel takes focus on open and on press | GP:37, 196 | native/src/ui/game.rs:176, 712, 736 | present | - | - |
| Picture painted from the game's shapes (clear, rect, circle, line, polygon, text), bounded sizes | lib/game/shapes.ts:20-25, 121-200 | native/src/play.rs:497 (`paint`) | present | - | - |
| Game language told to the game (en/de) | session.svelte.ts:128-129 | native/src/ui/game.rs:173; native/src/play.rs:242 (`language`) | present | - | - |
| Game sounds (ball, cushion, pocket, cue, cascade, fuse-chime, heavy-blast, drone-motor, flyover), respecting the toggle | session.svelte.ts:182-185; lib/game/sound.ts; runtime.ts:78 | native/src/ui/game.rs:293-340 (`Cmd::GameSound` at 333); native/src/net.rs (`Bank`) | present | - | - |
| Game stops if it does not answer (3 s watchdog) / fails | session.svelte.ts:118, 130-135 (`games.ended.stuck`, `games.ended.failed`) | fuel in crates/game, reported as `Event::Stopped(why)` (native/src/play.rs:184) | present | play.rs: `games.ended.stuck` / `games.ended.failed` |  |
| End reasons: connection lost, tables switched off, table closed, server removed | app:121, 129-132, 714, 983 (`games.ended.lost/off/closed/removed`) | native/src/net.rs:674 (`GAMES_OFF`), 1900-1935, 2087 (English literals); native/src/ui/game.rs:80-106, 203-217 | present | net.rs `table_gone` with `games.ended.lost/off/closed/removed` |  |
| Game starts when as many sit as the invitation says; first N are the seats, later ones watch | app:992-1031 | native/src/net.rs:614-631, 2600-2610, 2721; native/src/ui/game.rs:184-201 | present | - | - |
| Moves sealed and signed per seat, relayed with `table_send`; incoming `table_data` verified before the game sees it | session.svelte.ts:148-156; lib/game/seal.ts; srv:1503, 1651 | native/src/net.rs (`TableLink`); crates/game | present | - | - |
| Two shipped games: Pool (2), Schrottdrift (2–8), named in invitations by name + module SHA-256 | lib/game/games.ts:15-18 | native/src/play.rs (`GAMES`) | present | - | - |

### Cases: Collection.svelte, CaseOpening.svelte, GiftCases.svelte, ItemGrid.svelte, SkinBand.svelte, cases.ts, skin.ts, unbox.ts

Native has all of it: the UI in `native/src/ui/cases.rs` (dialog, scene, gift, news), the skin picture in `native/crates/skin` (kept by `native/src/skin.rs`), the opening's plan and sounds in `native/src/unbox.rs`. The core carries the wire: `Request::CaseOpen/CaseWear/CaseDrop` (core/src/wire.rs:307-320), `Action::Cases/CaseGift` (wire.rs:463-475), `Member.skin/card` (wire.rs:595-604), `CaseState` (wire.rs:676-730).

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Collection dialog (from own card, from the case news) | Collection.svelte:213; PC:399; Pk:36-39 | native/src/ui/cases.rs:698-706, 1255-1560; native/src/ui/members.rs:526-542 | present | on purpose: as tall as it may be whatever it shows, so its buttons stay under the pointer; the items and what stands beside them scroll each by themselves, as in the web client, the edge faded where more is below | - |
| Open a case (button; "Open another"; asking state; 1 request `case_open`; gives up after a wait) | Collection.svelte:143-164, 233-235 | native/src/ui/cases.rs:724-762, 1328-1332, 622-640 | present | - | - |
| Opening scene: latch, strip, reveal; sound by tier; calm under less-motion | CaseOpening.svelte:48-90, 181-195; unbox.ts | native/src/ui/cases.rs:189-250, 359-400, 490, 1579-1765; native/src/unbox.rs | present | - | - |
| The crate squashes unevenly; the strip's mark jumps at each tile; each tile of the strip its own picture | CaseOpening.svelte:92-104, 118-121, 155-160 | native/src/ui/cases.rs (`squash`, `mark_jump`, `strip_asks`, `scene_view`); native/src/unbox.rs (`throw`: the strip thrown when a case is asked for) | present | the crate is made lower by its scale and wider by the room between its letters; the mark's jump is not clipped at the strip's edge, where the web's is; tiles flying past are drawn from a picture a quarter of their size | - |
| Reveal: tier, finish, pattern, heat, odds | Collection.svelte:220-227 | native/src/ui/cases.rs:267-300, 1579-1765 | present | on purpose: the reveal shows the item and its tier; finish, pattern, heat and odds stand once, in the picked item beside it | - |
| Refusals said: no case, collection full ({max}), cases off, no answer, other | Collection.svelte:141, 177-186, 251-253 | native/src/ui/cases.rs:708-722 (`blocked`), 633, 739, 1374-1377 (`cases.refused.*`) | present | - | - |
| Count of unopened cases held | Collection.svelte:244 | native/src/ui/cases.rs:1360-1362 (`cases.held`) | present | - | - |
| Odds table per tier | Collection.svelte:257-259; skin.ts:10 | native/src/ui/cases.rs:1385, 1756 | present | - | - |
| Shelf of items (virtualised grid), count "N of max", filter by tier, order newest/rarest | Collection.svelte:274-295; ItemGrid.svelte:17-21, 99-124 | native/src/ui/cases.rs:1406-1520, 1766-1872 (`shelf_row`) | present | - | - |
| Pick an item: large picture, facts, "Wear" / "Take off" (`case_wear`) | Collection.svelte:303-331 | native/src/ui/cases.rs:763-778, 1873-1974 | present | - | - |
| Discard an item with confirmation (`case_drop`) | Collection.svelte:116-120, 320-332 | native/src/ui/cases.rs:779-794, 1925-1962 | present | - | - |
| "Wear" straight after opening; "on your card" note | Collection.svelte:238-241 | native/src/ui/cases.rs:1348-1358 | present | on purpose: once shown, what was in the case is the picked item beside the stage, and Wear (or Take off) is there, not repeated under the stage | - |
| Preview of one's own card with what it shows (picture covers / wearing / plain), "Take off" | Collection.svelte:339-366 | native/src/ui/cases.rs:1975-2062 (`mine_view`) | present | - | - |
| How cases are earned: minutes in voice, per-day cap, today's count, whether one's group earns, timer with progress (running/paused/done) | Collection.svelte:372-398 | native/src/ui/cases.rs:2064-2145 (`how_view`) | present | - | - |
| Gift cases (owner): member select (or fixed member from the person menu), count 1..limit, Give, result/refusal text | GiftCases.svelte:17-74; Dlg:363, 396-398 | native/src/ui/cases.rs:804-860, 1117-1250; native/src/ui/members.rs:1025-1028 | present | The count is a number field (`dialogs::number_box`); where it is none or above the limit the button says "Give cases" and does nothing, as the web's | - |
| Skin band on every card: generated picture by seed/tier/heat (5 tiers, finishes, foil/glare) | SkinBand.svelte; skin.ts:7-103, 487; UC:62 | native/src/ui/cases.rs:860-930 (`band`, `card_picture`); native/crates/skin | present | - | - |
| What moves over a band: the gloss under the pointer, the foil drifting and following the pointer, the stars of gold twinkling; still under less motion | SkinBand.svelte:27-34, 36-44, 80-140; skin.ts:38-52 | native/src/ui/sheen.rs (live values, one tick ten times a second, eight bands at most); native/src/ui/cases.rs (`band`) | present | laid over, not blended (`overlay`, `color-dodge`): LOOK.md; still too while the window is behind others | - |
| "Fuse…" beside the shelf where the server lists `case_craft`; with too few of a tier, or cases off, it says why instead | Collection.svelte (`startFusing`, `tooFew`) | native/src/ui/fuse.rs (`fuse_start`, `fuse_too_few`) | present | - | - |
| The tiers that can be fused, with how many of each; the shelf shows the chosen one alone, the oldest first, the item on the card barred | Collection.svelte (`fusingStage`); ItemGrid.svelte (`picking`) | native/src/ui/fuse.rs (`fuse_stage`); native/src/ui/cases.rs (`shelf_row`) | present | - | - |
| Pieces picked and taken out, flying between the shelf and their place; "Fill up" with the oldest one after another; what another device gave away falls out | Crucible.svelte (`put`, `take`); Collection.svelte (`fill`) | native/src/ui/fuse.rs (`fuse_toggle`, `fuse_flights`, `fuse_poll`) | present | - | - |
| The crucible: mould, glow and fire grow with every piece, "7 of 10", what becomes what and that it is for good | Crucible.svelte; Collection.svelte (`recipe`) | native/src/ui/fuse.rs (`fuse_mould`, `fuse_stage`) | present | - | - |
| Fused: the light goes out in every theme, leaning in while the server is asked, running together, the silence, the strike; "Skip"; a fade under less motion; its sounds | Crucible.svelte (`ask`, `run`, `skip`); unbox.ts (`fusing`, `laid`) | native/src/ui/fuse.rs (`fuse_bowl`, `fuse_made`); native/src/unbox.rs (`fuse_sound`, `laid_sound`) | present | - | - |
| A full crucible says so, shakes its head at one more and dims what has no place; a piece taken out by the keyboard hands the focus on; in a low window the crucible is brought into view when it burns | Collection.svelte (`toggle`, `showCrucible`); Crucible.svelte (`nudge`, `take`); ItemGrid.svelte (`over`) | native/src/ui/fuse.rs (`fuse_lay`, `fuse_remove`, `fuse_ask`); native/src/ui/cases.rs (`shelf_row`) | present | The shelf scrolls by itself under the crucible, so the focus is never behind it | - |
| Refused (gone, worn, off, other) or not answered: said, and every piece back in its place | Collection.svelte (`notFused`); Crucible.svelte (`back`) | native/src/ui/fuse.rs (`fuse_refused`); native/src/cases.rs (`not_fused`) | present | - | - |
| What came of it: tier, finish, pattern, heat, from what; "Put it on your card", "Fuse more", "Done"; it stands large in the crucible alone and is marked on the shelf, and nothing under the crucible moves | Collection.svelte (`fusingStage`, `beside`) | native/src/ui/fuse.rs (`fuse_made`, `fuse_stage`, `Melt::told`, `fuse_settled`) | present | The crucible stays at the top while the shelf is scrolled, the web's goes along | - |
| Case news notice at the top (time / gift), Show / Dismiss | Pk:22-47 | native/src/ui/cases.rs:1022-1080 | present | - | - |
## Inventory: settings, dialogs, channel settings, moderation, changelog

Read in full: `client/src/components/{SettingsDialog,Dialogs,Modal,ChannelSettings,Moderation,Changelog}.svelte`, `client/src/lib/{settings.svelte,themes,look,colour,zoom,i18n.svelte,identity,changelog}.ts`; native `ui/settings.rs` (all), `ui/dialogs.rs` (state, behaviour, every dialog view, audit `describe`), `ui/i18n.rs`, `store.rs` (Prefs), parts of `ui.rs`, `ui/sidebar.rs`, `ui/theme.rs`, `offer.rs`, `desktop.rs`, `core/src/identity.rs`, and Rune's modal/focus (`rune/src/el/focus.rs`).

Paths: **E** = `client/src/`, **N** = `native/src/`. Status: `present`, `partial`, `absent`, `in work (…)` (another session is building it; current state described), `n/a` (browser/Electron only, nothing to port). Size: S (<~50 lines, certain), M, L.

Things asked about that **neither** client has (so no row): delete account/identity, audit-log filters, role editing inside these dialogs (roles are set from the person card, another slice), categories of channels, kick/ban lists other than "Bans", invite "role" option. The invite options are expiry and uses only.

### Modal.svelte (frame of every dialog)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Escape closes | E components/Modal.svelte:18-22 | N ui.rs:4566 (`cancel`); N ui/dialogs.rs:1581 (`modal_tx`) | present |  |  |
| Press beside the panel closes | Modal.svelte:50 | dialogs.rs:1581 (`modal_tx(true, …)`) | present |  |  |
| Close button (x) with label `common.close` | Modal.svelte:54 | dialogs.rs:1597-1615 (`title`) | present |  |  |
| Tab / Shift+Tab kept inside the dialog (focus trap) | Modal.svelte:23-38 | dialogs.rs (`dialog_view`: `modal_tx`; Rune `El::modal` traps focus), tests/look.rs (a hundred Tab and a hundred Shift+Tab in the settings: `dialog-focus settings false` is never said) | present | Tried | |
| Focus goes into the dialog on open, back to where it was on close | Modal.svelte:41-45 | ui.rs (`Client::open`: `dialog_opener`, a menu's opener from a menu's entry; `close`: `focus_when_shown`); dialogs.rs (`dialog_view`: a dialog with no field focuses its panel, ringless and out of the Tab order; the confirmation its button, ringed) | present | | |
| Background inert, veil | Modal.svelte:50, 63-74 | dialogs.rs:1582-1591 (`material::veil`) | present |  |  |
| Sizes: default 416, `wide` 520, `large` 720, `huge` 920; max height 720; content scrolls | Modal.svelte:76-100, 115 | dialogs.rs (`dialog_view`, `scrolled`) | present | Widths follow the web (416 / 520 / 720 / 920; moderation and channel settings 520; files 920; collection 960). The head stays and the rest scrolls once the dialog is taller than the window lets it be: server settings, groups, moderate (`scrolled`), notifications, channel settings and files; the moderation list scrolls under its tabs; On purpose other than the web: what scrolls fades at an edge while something is under it (`scroll_edge_fade`), with room below for the last focus ring | |
| Dialog is `role=dialog aria-modal`, named by its title | Modal.svelte:51 | dialogs.rs (`dialog_view`: the panel's `.label` is the title, which `title()` hands over) | present | | |

### SettingsDialog.svelte — frame and navigation

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Six pages: Profile, Voice, Screen, Messages, Look, About (`settings.tab.*`) | E components/SettingsDialog.svelte:54-67, 349-364 | N ui/settings.rs:17-25, 368-375 | present |  |  |
| Screen page only where sharing is possible (`voice.canShare`) | SettingsDialog.svelte:65 | settings.rs (always listed) | present | in the desktop app `getDisplayMedia` is always there, so its page is always listed too | |
| Reopening lands on the page left last (until restart) | SettingsDialog.svelte:4, 69, 72-73 | native/src/ui/settings.rs (`SettingsDialog::new`, tab `on_press`); `Client::last_settings_tab` | present | built with this inventory | |
| Opened on Profile from one's own card (`open: 'profile'`) | SettingsDialog.svelte:27; Dialogs.svelte:171; PersonCard.svelte:395 | members.rs:519-525 (`card-profile`, `people.editProfile`, opens `SettingsDialog::new`) | present |  |  |
| Arrow keys / Home / End move between tabs; roving tabindex; `role=tablist/tab/tabpanel` | SettingsDialog.svelte:82-98, 349-366 | settings.rs:359-399 (`focus_group`, role `tablist` / `tab`, `focus_selected`) | present | Arrow/Home/End movement is Rune's `focus_group`; not verified in a run here; On purpose other than the web: a hovered tab only brings up its words (no ground of its own), and the chosen one is set in medium weight as well as on the surface |  |
| Dialog is `large` (720), page min height 600, nav 168 wide, sticky | SettingsDialog.svelte:346, 1011-1024 | settings.rs:413-444; dialogs.rs:1555 | present |  |  |
| Narrow window: tabs above the page, three to a row | SettingsDialog.svelte:1031-1048 | native/src/ui/settings.rs (`NARROW` 640 points: `settings_view`; `parts::seg_option_in`) | present |  |  |
| Mic test and monitoring stop on leaving the Voice page and on closing | SettingsDialog.svelte:74-78, 118-121 | settings.rs:394-396; ui.rs:3262 (`end_mic_test`) | present |  |  |
| Shortcut to open settings | (button in sidebar only) Sidebar.svelte:674 | ui.rs:4043-4046 (Ctrl+,), sidebar.rs:994 | present | Native has a shortcut the web has not |  |

### SettingsDialog — Profile

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Name field, max length = least `limits.name` of the servers (else 32), `autocomplete=nickname` | SettingsDialog.svelte:369-380; app.svelte.ts:843-846 | settings.rs:458-464, 483 (`crate::names::HARD` while typing; `own_name_limit`, dialogs.rs:698, = least `limits.name`) | present |  |  |
| Save button appears once the name differs; Enter submits | SettingsDialog.svelte:123, 381-383, 221-224 | settings.rs:458-499 | present |  |  |
| Name checked before sending: `core.name.empty` / `core.name.long` / `core.name.invisible`, Save disabled, error under the field | SettingsDialog.svelte:125, 382, 385; util.ts:153-164; protocol.ts:720-730 | names.rs:1-155 (`problem`, `error`, `sendable`, `limit`); settings.rs:459-464, 494-495, 535; dialogs.rs:33 (`name_problem`): create channel (1881), rename server (2995), new group (2495), rename channel (2648), settings.rs:222-232 | present |  |  |
| Name sent to every connected server (`set_name`), kept locally | app.svelte.ts:849-860 | settings.rs:222-238; net.rs (`Cmd::SetName`) | present | Native says `common.done` as a notice |  |
| Avatar shown at 56 px | SettingsDialog.svelte:387 | settings.rs:474 (`own_face`, ui/card.rs:330) | present | what the server in view has, else the copy kept here (decoded off the window's thread, `net.rs` `show_own`) | |
| Choose picture (PNG/JPEG/GIF filter), prepared for the strictest server, sent with `set_avatar` | SettingsDialog.svelte:388, 392-399, 183-194; app.svelte.ts:757-770 | settings.rs:242-285, 515-522, `prepare_picture` 2267; net.rs `Cmd::SetAvatar` 2223 | present | File dialog has no type filter (`FileDialogOptions::default()`); a wrong type is refused afterwards with `core.picture.type` | S |
| Remove picture (only when there is one) | SettingsDialog.svelte:389-391 | settings.rs:523-528 | present | see avatar row |  |
| Hint `settings.picture.hint`; error under the row | SettingsDialog.svelte:401-402 | settings.rs:537; error as notice settings.rs:281 | present | Error is a passing notice, not a line under the row; Now under the row, as on the web (`SettingsDialog::note`, `set-pic-note`), and a notice only where the settings are closed |  |
| Card picture: band preview (picture or worn skin), Choose, Remove, hints `settings.card.hint/hintSet`, error; only where a server offers it (`cardOffered`); `set_card` | SettingsDialog.svelte:196-219, 405-422; app.svelte.ts:804-830; look.ts:45-68 (`cardCut`, `fitsCard`) | native/src/ui/card.rs:251 (`card_section`), settings.rs:548 | present | the band shows what the server in view holds, else the copy kept here, else what is worn or the key's picture; the error is a line under it, as on the web; the file dialog has no type filter; On purpose other than the web: with no picture chosen, a caption under the band says what stands in for one ("Made from your key" / "The item you wear") | |
| Identity heading, explanation with term tip (`settings.identity.about`, `keyTip`) | SettingsDialog.svelte:425-430 | settings.rs:539-579 | present |  |  |
| Public key shown short (`shortId`), full key as tooltip, term tip `pubKeyTip` | SettingsDialog.svelte:432-437 | native/src/ui/settings.rs (`set-id-short`, tooltip: the whole key) | present | built with this inventory; On purpose other than the web: sixteen hex signs in four groups, not eight, selectable; "Copy key" right after it | |
| Copy key to clipboard, button turns to "Copied" | SettingsDialog.svelte:226-228, 438 | settings.rs:572-578 (`tx.copy`, notice `common.copied`) | present | The button's label turns to "Copied" until the settings close; Labelled "Copy key" and placed right after the key |  |
| Export identity: file `schatter-identity-<8 hex>.json`, `{type:'schatter-identity', v:1, secret, name}` | SettingsDialog.svelte:230-240, 441; identity.ts:83-86 | settings.rs:288-312, 580-604; core/src/identity.rs:111-122 | present | Native writes the file private (0600) and shows where `identity.json` is kept (`native.identity.file`); On purpose other than the web: what came of it is said under the identity (where the file went, and that whoever has it can be you; `set-id-note`), not as a notice |  |
| Import identity from file (.json filter); error `core.identity.notFile` (not JSON / wrong type) or `core.identity.damaged` (bad secret); name kept if file has none or an unusable one; status line `settings.identity.imported` | SettingsDialog.svelte:242-256, 442-453; identity.ts:88-104; app.svelte.ts:1064-1081 | settings.rs (`import_identity`, `import_failure`); core/src/identity.rs; net.rs | present | `notFile` for what is no identity file, `damaged` for one whose secret is not 64 hex digits (`a_file_that_is_no_identity_says_so`); the old picture is let go with the old key; On purpose other than the web: "Replace with a file…", at the other end of the row from Export; another key than the one in use is asked about first (Export first / Replace / Cancel, `Then::ReplaceIdentity`), and the file of the one replaced is kept as `identity.previous-<8 hex>.json` (`Store::replace_identity`); errors and success are said under the identity | |
| A password on the exported file, suggested and typed twice; asked for wherever a file goes in (settings, first start, dropped on the window, opened with the program) | IdentityExport.svelte, IdentityUnlock.svelte, lib/idfile.ts (worker: idfile.worker.ts) | ui/identity.rs (`Export`, `Unlock`), core/src/idfile.rs | present | the same form and words, held to the same test vectors; in the web's settings the form stands under the buttons, here it is a dialog over them |  |
| The desktop app's key sealed with the system's keyring; how it lies is said in the settings, with "Seal it now" and "Switch sealing off", which is also offered once to whoever had to enter the keyring's password at a start; where it does not open: try again, an exported file, someone new (`Locked.svelte`) | lib/keyring.svelte.ts, desktop/keyring.js | keyring.rs, store/seal.rs, ui/identity.rs (`Shutter`) | present | on KDE the desktop app goes to KWallet, which may ask, so it seals only on "Seal it now"; the native client goes to the Secret Service, which says whether it is locked; each seals in its own way, so neither opens the other's (`safeStorage` is Chromium's own form): moving from the desktop app then takes an exported file, and brings the servers along (`migrate::servers_after`). The web asks in the settings themselves before it switches off, here a dialog over them does. A browser has no keyring a page could ask. On purpose other than the web: the plain key goes after a restart of the computer in both (on Windows: of the program), but here one key seals all files, so it is tried on an identity that is nobody's (`identity.keyring.json`) and what comes in later is sealed at once; the settings also say where a sealed file could not be written (the web: no room for the sealed key), and how many others still lie open (`native.keyring.unwritten`, `.beside`), as only here there are several; a folder chosen by hand (`$SCHATTER_NATIVE_DIR`) is not sealed |  |
| Leaves voice on import, reconnects everywhere as the new identity | app.svelte.ts:1067 | net.rs:2203-2222 (`forget_voice`, `end_call`, reconnect of every server) | present |  |  |

### SettingsDialog — Voice

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| "No voice in this browser" / "needs HTTPS" hint | SettingsDialog.svelte:457-461 | — | n/a | | |
| Microphone select: system default + devices (`settings.voice.microphone`, `systemDefault`, `microphoneN`); default `''`; reacquires input | SettingsDialog.svelte:462-472; settings.svelte.ts:100 | settings.rs:712-740, 730 (`Cmd::Devices`), store.rs | present | Native lists by name, at most 16 |  |
| Output device select | — | settings.rs:741-751, 1020 (`native.device.output`) | present (native only) |  |  |
| Mode: when I speak / always / push to talk (`settings.voice.vad/open/ptt`), default `vad` | SettingsDialog.svelte:474-514; settings.svelte.ts:104 | settings.rs:675-711 | present |  |  |
| PTT: hint + key button, "Press a key", Escape cancels; default `Backquote` | SettingsDialog.svelte:516-524, 334-341; settings.svelte.ts:107 | native/src/ui/settings.rs (`key_name`: `Key::Modifier`; `captured`, `caps_chosen`), ui.rs (`key`, `poll`), capslock.rs, main.rs (`modifier_keys`) | present | Shift, Ctrl, Alt and Super alone (either side) arrive as `Key::Modifier` (Rune's `App::modifier_keys`) on X11, Wayland and Windows; Caps Lock comes as no key event, so it is asked of the system while the window is in front (X11: `QueryKeymap`; Windows: `GetAsyncKeyState`), and under Wayland, which says nothing of it, it cannot be the key: the settings say so (`native.settings.pttNoCaps`). Not tried on a real Windows or Wayland desktop |  |
| PTT: "Also while another program is in front" with what it means on this desktop, the warning of a key that writes, the key the desktop took (which is not said to be the one on the button where it is another, `pttHintPortalOther`), and why it cannot be had (`settings.voice.elsewhere*`) | SettingsDialog.svelte (`ptt-elsewhere`) | ui/settings.rs (`elsewhere_rows`) | present |  |  |
| "Always" hint (`settings.voice.openHint`) | SettingsDialog.svelte:525-527 | settings.rs:785-786 | present |  |  |
| "No gate here" hint (`settings.voice.noGate`) | SettingsDialog.svelte:529-531 | — | n/a | Native always has its gate | |
| Gate threshold on the level meter: −70…−10 dB, step 1, default −45; value shown in dB with tip | SettingsDialog.svelte:532-552; settings.svelte.ts:13-14, 105 | native/src/ui/settings.rs (`on_meter`, `nearest`, `mic_meter`); native/crates/gate/src/lib.rs (`threshold_db`, `MIN_THRESHOLD_DB` −70 to `MAX_THRESHOLD_DB` −10, `floor_db`, `step_db` for what an older version kept); store.rs (`voice.json`: `threshold` in dB, the old `sensitivity` step still read) | present | The whole range, −70…−10 dB, in steps of 1 dB as the web's slider (61 levels); above −30 dB only the level moves, how sure of a voice the gate must be stays as at −30. The level's hint is the web's (`settings.voice.levelIdle`, `levelVoice`) |  |
| Live level bar, accent while open | SettingsDialog.svelte:538-541, 1248-1260 | settings.rs:1049-1072 | present |  |  |
| Level hint: idle / voice / noise (`settings.voice.levelIdle/levelVoice/levelNoise`) | SettingsDialog.svelte:553-559 | settings.rs:861-868 (`settings.voice.levelIdle` / `native.mic.level`) | present | Own wording (`native.mic.level`) in place of `levelVoice`; `levelNoise` cannot occur |  |
| Hold after speech: 100…1500 ms, step 50, default 300; label with value and tip | SettingsDialog.svelte:560-576; settings.svelte.ts:106 | settings.rs:184-197, 802-891; gate lib.rs | present |  |  |
| Microphone test start/stop (hidden while in a call) | SettingsDialog.svelte:580-585 | settings.rs:1104-1127 (`Cmd::MicTest`) | present |  |  |
| "Hear myself" checkbox, disabled unless testing or in a call | SettingsDialog.svelte:586-595 | settings.rs:1128-1140 (`Cmd::Monitor`) | present | On purpose other than the web: a box that cannot be switched fades its sentence too (`check_disabled`), and a box's focus ring has a control's corners |  |
| Voice error under the test (`voice.error`) | SettingsDialog.svelte:597 | ui/settings.rs (`mic_test`), net.rs (`Update::TestError`), ui.rs (`mic_test_error`) | present | Under the test row until the next try or while a call runs; no microphone, or none that opens, is said there and no test runs | |
| Join voice muted (default off) | SettingsDialog.svelte:599-602; settings.svelte.ts:122 | settings.rs:893-904 | present |  |  |
| Noise suppression (default on, tip) | SettingsDialog.svelte:607-612 | settings.rs:920-937 (`gate.clean`) | present |  |  |
| Echo cancellation (default on, tip) | SettingsDialog.svelte:613-618 | settings.rs:938-952 (`Cmd::EchoCancellation`) | present |  |  |
| Automatic gain (default on, tip) | SettingsDialog.svelte:619-624 | settings.rs:953-968 (`gate.level`) | present |  |  |
| Tones on/off (default on) | SettingsDialog.svelte:629-632 | settings.rs:969-980 | present |  |  |
| Tone volume 0.05…1 step 0.05, default 0.6, plays the join tone when chosen; only while tones are on | SettingsDialog.svelte:633-649; settings.svelte.ts:110 | settings.rs:981-1013 | present |  |  |
| Hint under tones (`settings.tones.hint`) | SettingsDialog.svelte:650 | native/src/ui/settings.rs (voice page, after the tones) | present | built with this inventory | |
| Global keys for mute and deafen (desktop only): capture button, "Press a key", Escape cancels, "None" button clears | SettingsDialog.svelte:653-669, 293-333 | settings.rs:1144-1230; desktop.rs:496-520 (`keys`), 539 (`global_name`) | present | Named `ctrl+alt+KeyM` (global-hotkey) instead of `Control+Alt+M` |  |
| Key rules: needs Ctrl/Alt/Super or F1–F24; hint `settings.keys.rules` with Super tip; deafen tip | SettingsDialog.svelte:293-302, 659-661, 676-680 | desktop.rs:539-; settings.rs:1219-1229 | present |  |  |
| "This key cannot be used" (`settings.keys.unusable`) for a key without modifier | SettingsDialog.svelte:325-327, 672-673 | settings.rs:1212-1216, 1256-1266 (`d.unusable`; a key without a modifier ends the capture and is said) | present |  |  |
| "Taken" hint when the system refuses the key; the key held before stays registered and stored | SettingsDialog.svelte:304-316, 670-671 | settings.rs:1177, 1212-1213; ui.rs:1397-1410 (`take_keys`); desktop.rs:496-518 | present | ui.rs `take_keys`: the refused key is not stored, the one before stays registered |  |
| Keep running in the tray when the window closes | (Electron tray, desktop/) | settings.rs:1024-1031 (`native.tray.keep`); desktop.rs:227-244 (ksni tray), desktop/windows.rs | present (native only) |  |  |

### SettingsDialog — Screen

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| What is shared: text and code / games and video (default `detail`), hint | SettingsDialog.svelte:685-714; settings.svelte.ts:127 | settings.rs:1279-1299 | present |  |  |
| Resolution 720p/1080p/1440p/source (default 1080), tip | SettingsDialog.svelte:716-726 | settings.rs:1300-1322 | present |  |  |
| Frames per second 15/30/60, kept per kind (default 30 detail, 60 motion), tip | SettingsDialog.svelte:727-736, 268-273; settings.svelte.ts:125-126 | settings.rs:1323-1347 | present |  |  |
| Bitrate: automatic or 2/4/6/8/12/16 Mbit/s (default 0 = auto), tip | SettingsDialog.svelte:738-748; settings.svelte.ts:25 | settings.rs:1348-1370 | present |  |  |
| "Up to N Mbit/s" from table × 1.5 for motion, under 0.9 × server's `screen_mbit` (20 default) | SettingsDialog.svelte:264, 749; settings.svelte.ts:146-155, 222-232 | settings.rs:1371-1387, 1433-1435 | present |  |  |
| "Sending now: …" while sharing (`settings.screen.now`) | SettingsDialog.svelte:750-752 | settings.rs:1438-1447 (`settings.screen.now`, `share_detail` ui.rs:4623) | present |  |  |
| Sound of the share by program (`ShareSound`) on this page | SettingsDialog.svelte:753; settings.svelte.ts:84, 189 | native/src/ui/dialogs.rs (`programs_list`, used by the share menu and by `screen_tab` in settings.rs; refreshed each second while the Screen page is open: ui.rs `second`) | present |  |  |
| Running share follows a changed setting | SettingsDialog.svelte:283-286 | ui.rs (`share_follows`) | present |  |  |
| GPU encoding switch + restart hint (Linux Electron) | SettingsDialog.svelte:275-281, 754-763 | settings.rs:1453-1469 (`set-gpu`, `settings.screen.gpu` / `gpuHint`; Linux VA-API and Windows only) | present |  |  |
| What is shown / pointer in the picture | — | (share menu) store.rs:144-146 | present (native only) | | |

### SettingsDialog — Messages

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| System notifications on/off (default off) | SettingsDialog.svelte:768-777; settings.svelte.ts:118 | settings.rs:1522-1527 | present |  |  |
| Browser permission asked on switching on; "denied" hint; disabled where there are none | SettingsDialog.svelte:171-178, 773, 778-780 | — | n/a | | |
| Show what the message says (default on), disabled while notifications are off | SettingsDialog.svelte:781-790 | settings.rs:1484-1498, 1528 | present |  |  |
| Also notify on reactions to my messages (default off), disabled while notifications are off | SettingsDialog.svelte:791-800; settings.svelte.ts:121 | settings.rs:1499-1513, 1529; store.rs `notify_reactions`; ui/inbox.rs:915-943 (the notification, `chat.inbox.reactionNotify`) | present |  |  |
| Hint `settings.messages.countHint` | SettingsDialog.svelte:801 | settings.rs:1530 | present |  |  |
| Blink the taskbar icon: five switches (join, dm, poke, stream, leave; `settings.messages.blink*`) + hint | SettingsDialog.svelte:46-52, 803-812; settings.svelte.ts:64, 120, 187 | settings.rs:1535-1566 (five switches + `blinkHint`); attention.rs:45 (`should_blink`), 70 (`flash`: X11 urgency, Wayland focus request, Windows taskbar); ui.rs:2723-2726, 3913; triggers ui.rs:2598-2711 | present |  |  |
| Strip location from photos before upload (default on) | SettingsDialog.svelte:813-819; settings.svelte.ts:131 | settings.rs:1568-1577 | present |  |  |

### SettingsDialog — Look

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Language: system / English / Deutsch (default system), applies at once | SettingsDialog.svelte:822-830; i18n.svelte.ts:12-44 | settings.rs:1584-1599; ui/i18n.rs:15-52 | present | "System" reads `LANGUAGE/LC_ALL/LC_MESSAGES/LANG` only (i18n.rs:37-52): on Windows these are usually unset, so system = English | M (Windows: ask the OS) |
| Theme: system (half dark, half light) + 9 themes, each as a small picture, chosen one ringed; default system; unknown id → system | SettingsDialog.svelte:30-40, 831-863; themes.ts:11-21; settings.svelte.ts:133, 191 | settings.rs:1600-1700; theme.rs | present | Native adds Glass, Clear glass, Liquid metal |  |
| Accent of one's own on/off, with tip; starts at the theme's own hue and strength (`accentNow`) | SettingsDialog.svelte:165-168, 864-876; themes.ts:73-78 | settings.rs:1757-1776; theme.rs:489 (`theme_accent`) | present |  |  |
| Quick picks: red, orange, yellow, green, teal, blue, violet, pink (always shown, named, pressed state) | SettingsDialog.svelte:138-150, 877-890; themes.ts:33-42 | settings.rs:134-145 (`ACCENT_PICKS`), 1627-1659 (`set-picks`, named, ringed when worn); theme.rs:52 (`MAX_CHROMA = 0.3`) | present |  |  |
| Preview of the accent as ground and as writing | SettingsDialog.svelte:892-895 | settings.rs:1851-1867 (`set-accent-preview`, `settings.look.preview`) | present |  |  |
| Hue slider 0…359 step 1 with spectrum | SettingsDialog.svelte:897-912 | settings.rs:1821-1834 (`set-accent-hue`, slider 0…359, spectrum 1789) | present |  |  |
| Strength slider 0…0.3 step 0.005 with spectrum | SettingsDialog.svelte:913-928; themes.ts:30; client/public/theme.js:14 | settings.rs:147-154, 1835-1848 (`set-accent-chroma`, 60 steps of 0.005); theme.rs:52; `accent_colour` moves lightness per theme | present |  |  |
| Hint `settings.look.accentHint` | SettingsDialog.svelte:930 | settings.rs:1887 | present |  |  |
| Faces for people without a picture (default on) | SettingsDialog.svelte:932-935; settings.svelte.ts:111 | settings.rs:1889-1897 | present |  |  |
| Show less motion (default off) | SettingsDialog.svelte:936-939; settings.svelte.ts:112 | settings.rs:1898-1911 (`set-less-motion`, `prefs.less_motion`); ui.rs:1104, 1498, 3599-3603 | present |  |  |
| Window ground / browser bar follow the theme | themes.ts:95-105 | ui.rs (`set_window_backdrop`) | present |  |  |
| Stored accent cleaned (hue onto the circle, chroma into range, else none) | themes.ts:45-54; settings.svelte.ts:193 | store.rs (`Prefs::sane`) | present | Range now 0…0.3 as the web |  |

### SettingsDialog — About

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Version and build (`settings.about.version`; in the app also the app's version) | SettingsDialog.svelte:943-953 | settings.rs:1914-1924, `marked_mono` 2249 | present | settings.rs About (`settings.about.version`) |  |
| Free software line with link to the source (`settings.about.source`) | SettingsDialog.svelte:954-958; vite.config.ts:47 | settings.rs:1925-1957 (`settings.about.source`, link to `SOURCE` = `CARGO_PKG_REPOSITORY`, settings.rs:2245) | present |  |  |
| "What changed": changelog, newest first, running version open and marked, others folded | SettingsDialog.svelte:960-964; Changelog.svelte:1-49; changelog.ts | settings.rs:1967-1972, 2086-2155 (`notes_view`: newest first, running version open and marked, others folded); changelog.rs (`parse`, `current`, ≤200 releases, ≤20 000 lines, `include_str!("../../CHANGELOG.md")`); inline marks settings.rs:2166- | present |  |  |
| Update the app: loading / loaded + Restart / offer + Update or download link, with hint naming the server | SettingsDialog.svelte:965-988 | settings.rs:1977-2061 (`update_section`: loading / loaded + Restart / offer + Update or download link with size, SHA-256 as tooltip); ui.rs:4252 (`self_update`), 4395 (`load_update`), 4458 (`restart_to_update`); offer.rs, update.rs | present |  |  |
| "Get the desktop app" (download link, size, SHA-256) | SettingsDialog.svelte:989-1003 | — | n/a | Shown in a browser only | |

### settings.svelte.ts — what is kept (settings not on a page)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Settings kept on the device, unknown values brought into range on load | settings.svelte.ts:165-198 | store.rs (`Prefs::sane`) | present |  |  |
| Member list folded | settings.svelte.ts:51, 170 | store.rs; chat.rs; ui.rs | present |  |  |
| Server banner folded | settings.svelte.ts:53 | store.rs:112; sidebar.rs:107-125 | present | | |
| Direct messages folded / archive folded (default open / folded) | settings.svelte.ts:55-56, 172 | store.rs:116-117, 262-263 (`dms_folded`, `archive_folded`); ui/inbox.rs:233-272 | present |  |  |
| Soundboard volume 0…1 (default 0.6) | settings.svelte.ts:58, 117 | store.rs:113, 252; soundboard.rs:64-101 | present | Native steps 0.1…1.0 | |
| Per-person voice volume 0…2 | settings.svelte.ts:70, 208-211 | store.rs:123, 253-261 | present | | |
| Per-person screen-sound volume 0…2 | settings.svelte.ts:86, 213-216 | store.rs:124; screens.rs:167-216 | present | | |
| Newest app version noticed per server | settings.svelte.ts:90, 181-186 | store.rs:121, 262-266; ui.rs:3030-3036 | present | | |
| Programs whose sound a share carries (≤64) | settings.svelte.ts:84, 188-189 | store.rs:149, 225-226, 289-300 (≤32) | present | | |
| Migrations of older stored keys (`schatter.members`, `dmFolded`, `screenGameFps`) | settings.svelte.ts:168-177 | migrate.rs:326, 387 (`lessMotion`, `screenGameFps` …; first start takes the Electron app's settings over) | present |  |  |
| `keyLabel`: names for Space, Ctrl, Shift, Alt, Caps Lock | settings.svelte.ts:235-252 | settings.rs (`key_label`: Space, Ctrl, Shift, Alt and Super either side, Caps Lock, letters, F-keys) | present |  |  |

### i18n.svelte.ts / identity.ts / look.ts / colour.ts / zoom.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Words in English and German, English as fallback, `{name}` filled in | i18n.svelte.ts:12-58 | i18n.rs; native/build.rs | present |  |  |
| Plurals (`_one`/`_other` by `Intl.PluralRules`) | i18n.svelte.ts:60-76 | i18n.rs:92-98 | present | English/German rule only | |
| Marked parts of a text (`<tag>…</tag>`) | i18n.svelte.ts:78-98 | i18n.rs:133-; settings.rs:1623-1636 | present | | |
| Numbers and dates as the language writes them | i18n.svelte.ts:100-113 | ui/i18n.rs (`decimal_mark`, `localized`, `decimal`); ui/time.rs | present | The mark of a language is one table (a comma in German); no replace at the places that show a number. Count in `tn` not grouped | |
| Identity made on first start, kept, signed with | identity.ts:26-30, 41-81 | core/src/identity.rs:61-109; store.rs:410-424; main.rs:138-141 | present | | |
| Stored identity that cannot be read is set aside, a new one made, and the person told (confirm dialog `core.identity.setAsideTitle`) | identity.ts:32-73; app.svelte.ts:214-223 | store.rs (`identity_or_aside`, `SetAside`); main.rs; ui.rs (`started`: the dialog) | present | The file is moved as it is to `identity.unreadable.<ms>.json` (never over another), a new identity is made and kept, and a dialog says so (`native.identity.setAside`); where the file cannot be moved it stays, the new identity is not kept and the dialog says that (`native.identity.kept`). Tried by `an_identity_file_that_cannot_be_read_is_put_aside` and the unreadable identity in `tests/e2e.rs` | |
| `lookOf`/`cardLook`/`factsOf`: a worn item's picture | look.ts:16-32 | skin.rs:63-101 (`Look::of_item`, `card`, `facts`) | present |  |  |
| `cardCut`/`fitsCard`: shape of a card picture | look.ts:34-68 | native/src/ui/card.rs:44 (`card_cut`), 81 (`fits_card`), 116 (`make_card`: the web's five tries, decoded within `fetch.rs`'s bounds) | present | test `ui::card::tests` | |
| `cssColour`: only `#rrggbb` from a server is drawn | colour.ts:74-79 | dialogs.rs (`chosen(..)` parses the colour); ui/colour.rs | present |  |  |
| Picture viewer zoom: wheel, pinch, buttons/keys (×1.25), up to 8×, pan, double click | zoom.ts:1-102 | ui/viewer.rs:113-150 (`zoom_to`, `zoom_by`, fit / 100 % toggle), 398 (`viewer_view`) | present |  |  |

### Dialogs.svelte — add server

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Field (placeholder `chat.example.org`, focused), Add disabled while empty, Enter submits | Dialogs.svelte:61-65, 172-193 | dialogs.rs:1617-1652, 522-555 | present |  |  |
| Bare host → https (http for localhost/127./10./192.168./[::1]); invite or claim after `#` | lib/address.ts:74-; app.svelte.ts:677-693 | native/src/ui/dialogs.rs (`parse_address`) | present | codes percent-decoded; built with this inventory | |
| Error `core.add.notAddress` under the field | app.svelte.ts:679; Dialogs.svelte:188 | dialogs.rs:527-537, 1638 | present |  |  |
| Plain http refused outside this computer/own network (`core.add.httpsOnlyApp`) | app.svelte.ts:680-681; address.ts:67-72 | dialogs.rs:530-532 (`Address::plain_http_refused`, core/src/address.rs:109, `core.add.httpsOnlyApp`) | present |  |  |
| Known server: only gone to; invite handed on if not yet in | app.svelte.ts:682-685 | dialogs.rs:538-555 | present |  |  |

### Dialogs.svelte — invite

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: mods and up, or members where the owner allows and one is not timed out (`canInvite`) | Sidebar.svelte:219-224; server.svelte.ts:701-705 | sidebar.rs; ui.rs:377 (`can_invite`) | present | built with this inventory |  |
| No link is made by opening or by changing options: "Create link" button makes it (`act invite_create`); a link made earlier in the session for the same options is shown again (`madeInvite`) | Dialogs.svelte:28-31, 45-51, 144-158, 214-221; server.svelte.ts:3233-3257 | dialogs.rs:607-682, 1731-1878 | present | built with this inventory: a link is made by "Create link" only; other terms let go of the link there is |  |
| Link field read-only, mono, selected on focus; placeholder "No link"/"Creating a link" | Dialogs.svelte:204-212 | dialogs.rs (`invite_view`, `InviteDialog::set_code`) | present | A read-only field, as on the web: reached with Tab, chosen whole as it takes the keys, copied with Ctrl+C, not changed | |
| Copy link, button turns to "Copied" | Dialogs.svelte:165-167, 220 | dialogs.rs:1786-1803 (`tx.copy`, label "Copied") | present |  |  |
| Refusal shown under the field (`inviteError`, e.g. rate limit); button disabled while creating or offline | Dialogs.svelte:160-163, 196-197, 217, 223-225 | native/src/ui.rs (`Frame::Error` fills `InviteDialog.error`); native/src/ui/dialogs.rs (`invite_view`, `dlg-invite-error`) | present | built with this inventory | |
| Expires: 1 hour / 1 day / 7 days (default) / never | Dialogs.svelte:26, 228-236 | dialogs.rs:607-610 (default week), 1757-1772 | present | Segmented control instead of select |  |
| Uses: any (default) / once / ten | Dialogs.svelte:27, 237-244 | dialogs.rs:1773-1787 | present |  |  |
| Lead names the server | Dialogs.svelte:202 | dialogs.rs (`dialogs.invite.lead`) | present |  |  |
| Link form `<server>/#invite=<code>` | server.svelte.ts `inviteLink` | dialogs.rs:1735 | present |  |  |

### Dialogs.svelte — create channel

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: admin/owner | Sidebar.svelte:269-282, 358, 416 | sidebar.rs (`can_manage`) | present |  |  |
| Kind text/voice (preset by where it was opened) | Dialogs.svelte:44, 251-258 | dialogs.rs:1879-1900 | present |  |  |
| Name field focused, max = `limits.channel_name`, Enter submits; `act channel_create` | Dialogs.svelte:81-88, 259-269; server.svelte.ts:3212 | dialogs.rs:684-696 (`name_limit`: `limits.channel_name`), 1879-1932, 799-820 | present |  |  |
| Name problem shown, Create disabled while empty or invalid | Dialogs.svelte:79, 270-274 | dialogs.rs:1881, 1910-1931 (`name_problem`; Create faded while empty or invalid) | present |  |  |
| "Visible to": everyone with guests, members up, moderators up, certain people or groups; where the server has `guests` | Dialogs.svelte:300-304; VisibleTo.svelte | dialogs.rs (`create_channel_view`, `Sees`) | partial | the first three; certain people or groups only in the channel's settings afterwards | S |

### Dialogs.svelte — server settings

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: owner only | Sidebar.svelte:287-292 | sidebar.rs | present |  |  |
| Server picture: preview, Choose (PNG/JPEG/GIF, shape kept), Remove (only when there is one), error under it; feature `avatar`; `set_icon` | Dialogs.svelte:99-112, 280-306 | dialogs.rs:3018 (`server_icon_preview`, ui/card.rs:339: at most 120 × 64, in its shape), `choose_picture` settings.rs | present | the error stands under the picture (`dlg-icon-error`, an alert) until another is chosen, a notice only where the dialog was closed meanwhile; the file dialog lists PNG, JPEG and GIF; tests `a_server_pictures_error_is_said_under_it`, `the_file_dialog_for_a_picture_lists_pictures` | |
| Name field (focused, max `limits.server_name`), Save disabled when empty/invalid, closes the dialog; `act server_update {name}` | Dialogs.svelte:90-97, 307-325 | dialogs.rs:2996-3027, 749-776 (`rename_server_go`: `names::sendable`, same name not sent, closes; Return saves via `default_button`) | present | On purpose other than the web: Save is also off while the name is the one the server has |  |
| Tables for games on/off + note; admins/owner where `table_switch`; `act tables {on}` | Dialogs.svelte:326-342; server.svelte.ts:3327-3334 | dialogs.rs:3028-3048 | present |  |  |
| Guest mode on/off (owner, feature `guests`): on asks whether the guests there are become members and whether to make a lobby, off asks once; `act guests {on, promote?, lobby?}` | Dialogs.svelte:113-125, 364-371; GuestMode.svelte | dialogs.rs (`guest_mode_view`, `Then::GuestsOff`) | present |  |  |
| Cases on/off + note; owner where `cases_switch`; `act cases {on}` | Dialogs.svelte:343-360; server.svelte.ts:1556-1620 | ui/cases.rs:1083-1114 (`cases_settings`: switch `act cases`, note) | present |  |  |
| Give cases (`GiftCases`), also as its own dialog from a person's menu (`gift-cases`) | Dialogs.svelte:361-364, 396-399 | ui/cases.rs:1108-1112, 1117-1127 (`gift_form`, `GiftCases` dialog, dialogs.rs:1559); person menu entry in members.rs | present |  |  |
| Collection dialog | Dialogs.svelte:394-395 | ui/cases.rs (`Dialog::Collection`, dialogs.rs:1558 `collection_view`) | present |  |  |
| Soundboard slots for members / moderators / admins, 0…64 each; feature `sound`; `sound_slots` | Dialogs.svelte:128-133, 366-389 | dialogs.rs (`number_box`, `slot`, `typed_slots`) | present | Number fields of digits, as many as 64 has, taken when Return is pressed or the field is let go of: nothing is none, more is 64; a request only where the number changed |  |
| Note under the slots (`dialogs.sound.note`) | Dialogs.svelte:390 | dialogs.rs:3089 | present |  |  |

### Dialogs.svelte — groups

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: admin/owner and feature `acl` | Sidebar.svelte:239-244 | sidebar.rs | present |  |  |
| List: colour, name, member count, Delete (`act group_delete`, no question); "no groups" hint; lead | Dialogs.svelte:404-420 | dialogs.rs:2488-2545 | present | Trash icon instead of a "Delete" button |  |
| New group: colour (free picker, default `#5b8c5a`), name (max `limits.name`), Create; Enter submits; `act group_create` | Dialogs.svelte:126, 135-142, 421-434 | dialogs.rs:2575-2617, 778-798 (`group_go`: `names::sendable`, free colour picker `colour::picker`, default `#5b8c5a`, Return via `default_button`, label `common.create`) | present |  |  |
| "Access defaults" button → channel settings for all channels | Dialogs.svelte:436-440 | dialogs.rs:2619-2634 | present |  |  |

### Dialogs.svelte — notifications (per server)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: feature `read` | Sidebar.svelte:249-254 | sidebar.rs | present |  |  |
| Server level: all / mentions (default) / none; `notify_set` | Dialogs.svelte:450-465 | dialogs.rs:1933-2060 | present |  |  |
| "Let people write to me directly" (feature `dm`); `dm_policy` | Dialogs.svelte:466-479 | dialogs.rs:1933-2060 | present |  |  |
| Per channel: same as server / all / mentions / none | Dialogs.svelte:480-497 | dialogs.rs:1949-1965 (`chat_channels`: text, then voice channels with a chat), 2014 (`dialogs.notify.voiceChannel`) | present |  |  |

### Dialogs.svelte — moderate (timeout / kick / ban one person)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Titles, leads, action button per kind | Dialogs.svelte:506-526, 576-582 | dialogs.rs:2061-2183 | present |  |  |
| Ban: "came with an invite (of X)" (`member_info`) | Dialogs.svelte:56, 527-533 | dialogs.rs:2061-2120 | present |  |  |
| Timeout for: 10 min / 1 h (default) / 1 day / 7 days / 4 weeks; `act timeout {until, reason}` | Dialogs.svelte:53, 534-546, 120 | dialogs.rs:2061-2120 | present |  |  |
| Ban for: until lifted (default) / 1 h / 1 day / 7 days | Dialogs.svelte:53, 538-542 | dialogs.rs:2061-2120 | present |  |  |
| Ban: delete their messages of nothing / hour / day / week / all | Dialogs.svelte:547-557 | dialogs.rs:2118-2137 | present |  |  |
| Ban: block the address too | Dialogs.svelte:558-561 | dialogs.rs:2061-2183 | present |  |  |
| Reason (focused, max `limits.reason`); Enter submits | Dialogs.svelte:563-573 | dialogs.rs (`moderate_go`; Return via `default_button`; `reason_limit`) | present | | |
| Cancel button | Dialogs.svelte:575 | dialogs.rs:2176-2181 (`dlg-moderate-cancel`) | present |  |  |
| Frames: `act kick`, `act ban {until, reason, purge, block_addr}` | Dialogs.svelte:114-124 | dialogs.rs:2184-2213 | present |  |  |

### Dialogs.svelte — confirm

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Title, body, Cancel, action (danger or primary) | Dialogs.svelte:586-608 | dialogs.rs:1653-1689 | present |  |  |
| The action button has the focus, so Enter confirms | Dialogs.svelte:597 (`use:autofocus`) | dialogs.rs:1678-1685 (`.autofocus()` on `dlg-confirm-go`) | present |  |  |
| Delete channel (text / voice / voice that is written in: three bodies) | Sidebar.svelte:80-96 | sidebar.rs:478-490 (`sidebar.confirm.deleteVoiceTextBody`); dialogs.rs | present |  |  |
| Delete message (own / someone else's) | Chat.svelte:675-684 | chat.rs; dialogs.rs (`Confirm`) | present | (chat slice) |  |
| Leave server (`act leave`; not the owner; feature `act`) | Sidebar.svelte:98-109; server.svelte.ts:3487-3494 | sidebar.rs:1129 (`has("act")` hides it on a server without `act`); dialogs.rs | present | hidden without `act`, as in the web client (sidebar.rs `has("act")`); channels, name, invites and roles go there as the older unsigned frames (`act_unsigned`) |  |
| Remove server from the list | app.svelte.ts:698-707 | sidebar.rs; dialogs.rs | present |  |  |
| Delete file | (FileBrowser) | dialogs.rs (`Confirm`) | present | (files slice) |  |
| Identity set aside notice | app.svelte.ts:214-223 | ui.rs (`started`, `Dialog::Confirm` with `Then::Nothing`) | present | A dialog with Close, as the web's | |

### ChannelSettings.svelte (one channel, or the access defaults)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: admin/owner (and `acl` for the lists) | Sidebar.svelte:395, 465 | sidebar.rs | present |  |  |
| Title: channel name, or "Access defaults" | ChannelSettings.svelte:97 | dialogs.rs:2648-2652 | present |  |  |
| Name (max `limits.channel_name`) with problem line, Save disabled when invalid | ChannelSettings.svelte:77-82, 100-109, 121 | dialogs.rs:2645-2649, 2662-2693 (`names::problem`, `name_limit` `limits.channel_name`; a name left as it is not judged) | present |  |  |
| Topic (max `limits.topic`) | ChannelSettings.svelte:110-113 | dialogs.rs:2694-2709 (cap 200 fixed) | present |  |  |
| Save sends only what changed (`act channel_update {name?, topic?}`); nothing if nothing changed | ChannelSettings.svelte:84-92 | dialogs.rs:707-747 (`save_channel`: only fields that differ; none if none; Return via `default_button`) | present |  |  |
| Move up / down (`act channel_update {position}`, one action) | ChannelSettings.svelte:115-120; server.svelte.ts:3440-3446 | dialogs.rs (`move_channel`, `moved_position`: one `channel_update`) | present |  |  |
| Lists heading and hint | ChannelSettings.svelte:126-129 | dialogs.rs:2727-2729 | present |  |  |
| Permissions listed: view, send, react, mention everyone, **manage messages**, attach (text); view, speak, share (voice); a voice channel that is written in gets the text ones too; the defaults dialog shows all eight | ChannelSettings.svelte:11-20, 50-52 | dialogs.rs:3805-3850 (`PERMS` with eight entries incl. `manage_messages`; `perms_for`: all eight for the defaults, voice chat gets the text ones when `voice_text`); dialogs.rs:2653-2654; test dialogs.rs:4607 | present |  |  |
| "Visible to" for one channel instead of the list for `view`; certain people or groups open the picker | ChannelSettings.svelte:56 | dialogs.rs (`channel_settings_view`, `Sees`) | present |  |  |
| Summary per permission: the names; else "Server default: …" from the defaults' list; else "Everyone" / "Moderators and up" (mention everyone, manage messages) | ChannelSettings.svelte:54-61 | dialogs.rs (`ChannelSettings::defaults`, asked for with `AclGet { channel: "" }` in `new`; `acl_summary`) | present | Where a channel has no list of its own and the defaults have one, "Server default: …" says it |  |
| Subject names: person, group ("a deleted group"), role subjects `r:member/mod/admin/owner` as "Everyone / Moderators and up / Admins / The owner" | server.svelte.ts:3472-3484 | dialogs.rs:3850-3875 (`subject_name`: `r:member/mod/admin/owner` → `core.acl.everyone/modsUp/admins/owner`; deleted group) | present |  |  |
| Change → picker: moderators and up, every group, every member by name (checkboxes) | ChannelSettings.svelte:63-70, 136-162 | dialogs.rs:2757-2800 (≤64 groups, ≤200 members) | present |  |  |
| Picker buttons: Cancel, Use default (`act acl_set {subjects: null}`), Only these (disabled while none is chosen) | ChannelSettings.svelte:72-75, 163-169 | native/src/ui/dialogs.rs (`dlg-acl-only`, disabled while none is chosen) | present | built with this inventory | |
| Lists loaded on open (`acl_get`), again after a change | ChannelSettings.svelte:42-44 | dialogs.rs:283-312, 1054-1176 | present |  |  |

### Moderation.svelte (bans, invites, audit log)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: mods and up with feature `mod` | Sidebar.svelte:259-264; server.svelte.ts:697-699 | sidebar.rs; ui.rs | present |  |  |
| Three tabs; each loads on showing (`bans_get`, `invite_list`, `audit_get`) | Moderation.svelte:11-25, 214-228 | dialogs.rs:2215-2260 | present |  |  |
| Bans: name (or first 8 of the id), "by X, until D / until lifted[: reason]" | Moderation.svelte:27-35, 232-237 | dialogs.rs:2262-2330 | present |  |  |
| Lift a ban (`act unban`, list reloaded) | Moderation.svelte:238; server.svelte.ts:3305-3306 | dialogs.rs:2262-2330 | present |  |  |
| "No bans" and the note under the list | Moderation.svelte:240-245 | dialogs.rs:2262-2330 | present |  |  |
| Invites: owner's switch "members may create invites" (`act server_update {invites_by}`) | Moderation.svelte:247-256; server.svelte.ts:3323 | dialogs.rs | present |  |  |
| Invites: code, "by X, used n [of m], expires D / expired / never" | Moderation.svelte:37-48, 257-262 | dialogs.rs | present |  |  |
| Revoke an invite (`act invite_revoke`, list reloaded) | Moderation.svelte:263-265; server.svelte.ts:3318-3319 | dialogs.rs | present |  |  |
| "No invites" | Moderation.svelte:267-269 | dialogs.rs | present |  |  |
| Copy an invite's code or link from the list | — | — | (neither) | | |
| Audit: actor, sentence, time, signed / signature does not fit / not signed | Moderation.svelte:271-284 | dialogs.rs:3786-3800 (`audit_mark`) | present | Unsigned is said more sharply (`native.audit.serverWord`, as a warning) |  |
| Audit: "Older" loads the next page (`audit_get {before}`); "empty" | Moderation.svelte:285-290 | dialogs.rs:3800-3835 (`audit_from`), 2471 | present |  |  |
| Audit sentence — leave, timeout (+ended, +reason), kick, ban (+purge, +reason), unban, voice mute/unmute, voice kick, invite create/revoke, channel create (text/voice/other), channel delete, server rename, file move, file delete, message delete | Moderation.svelte:87-123, 178-205 | dialogs.rs:3906-4170 (`describe`: test `every_action_of_the_audit_log_has_its_sentence` 4226); `ban` with `purge: false` is no purge (`yes("purge")`, 3974) | present |  |  |
| Audit sentence — role given (`roleOwner/Admin/Mod/Regular/Member/roleOther`) | Moderation.svelte:53-59, 89-92 | dialogs.rs:3948-3960 (`dialogs.audit.roleOwner/Admin/Mod/Regular/Member/Other`) | present |  |  |
| Audit sentence — who may invite (`invitesByMember`/`invitesByMod`/`serverChange`) | Moderation.svelte:178-182 | dialogs.rs:4105-4110 (`invitesByMember/ByMod`, `serverChange`) | present |  |  |
| Audit sentence — channel update (rename, rename+topic, topic, move, other) | Moderation.svelte:124-140 | dialogs.rs:3999-4020 | present |  |  |
| Audit sentence — acl_set (defaults / channel / gone / back to default) | Moderation.svelte:141-155 | dialogs.rs:4021-4069 | present |  |  |
| Audit sentence — group create / update / delete / member added or removed | Moderation.svelte:156-177 | dialogs.rs:4070-4105 | present |  |  |
| Audit sentence — tables on/off, cases (on/off/group), case gift | Moderation.svelte:183-194 | dialogs.rs:4111-4140 | present |  |  |
| Audit: what is not understood is said in words (`dialogs.audit.unknown`), never shown as it came | Moderation.svelte:61-74, 206-209 | dialogs.rs:3908-3911, 4170 (`dialogs.audit.unknown` for non-JSON and unknown `k`); test dialogs.rs:4431, 4490 | present |  |  |
| Audit filters | — | — | (neither) | | |

### Changelog.svelte / changelog.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| `CHANGELOG.md` bundled at build time and parsed into versions, groups, notes, items (≤200 releases, ≤20 000 lines) | changelog.ts:35-106; Changelog.svelte:5, 13 | changelog.rs:20-52 (`NOTES` = `include_str!("../../CHANGELOG.md")`, `parse`, ≤200 releases, ≤20 000 lines); settings.rs:2158-2163 | present |  |  |
| Versions newest first, each folded; the running one open and marked "This version"; "Not released yet" | Changelog.svelte:16, 26-34; changelog.ts:108-113 | settings.rs:2086-2155 (`notes_open`, ui.rs:1038), changelog.rs:198 (`current`); `settings.about.unreleased` / `current` | present |  |  |
| Items and notes drawn as text with the inline marks of messages (bold, italic, code, links), never as HTML | Changelog.svelte:19-24, 36-44 | settings.rs:2166-2243 (`inline_text`: ui/markup.rs `Inline`; links through `markup::target`, never HTML) | present |  |  |
