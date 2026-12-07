# What the Electron client can do, and whether the native client can

The native client is to take the place of the Electron client (`desktop/`
around the Svelte client in `client/`). This is the list of what the
Electron client can do, each line looked up in `native/src` and `core/src`:
`client/src` component by component, `desktop/*.js` function by function.
Nothing here is taken from `RELEASE.md` or a README; every line was read
in the code, and none of it was tried by hand. Line numbers are those of
the commit this was made on (`6658e51`, before the changes that came with
it), so they are a few lines off in the files it touched.

The words in the tables:

- **present**: the native client does the same.
- **partial**: it does part of it; the line says what is missing.
- **absent**: it does not.
- **in work**: another change under way builds it; the line says what the
  tree holds now. These are: the VA-API encoder; roles, guests, who
  reacted, the composer's limit and the audit log; the plain-http rule,
  the system's certificates, one instance, zoom and the tray; the inbox
  and direct messages with their archive; pictures and media in the
  messages, the picture viewer and the text of a voice channel; taking
  over from the Electron app, the updater and the changelog; capture on
  Windows; cases, the collection and skins; the settings' pages and
  keyboard; packaging; and a comparison of how both look.
- **n/a**: something only a browser in a window needs.
- **S**, **M**, **L**: how large the missing part is. S is under about
  fifty lines and certain.

## Summary

1136 lines in all: 726 present, 156 partial, 68 absent, 152 in work, 34 that only a browser needs. A line is one thing a person can see or do, or one frame of the protocol; some things stand in two tables (a request and the button that sends it), so the numbers say how much, not exactly how many.

| | present | partial | absent | in work | n/a | lines |
|---|---|---|---|---|---|---|
| The Electron shell | 16 | 3 | 2 | 9 | 7 | 37 |
| The app and the protocol | 198 | 37 | 9 | 31 | 16 | 291 |
| The chat | 129 | 26 | 15 | 20 | 0 | 190 |
| Sidebar, voice, screens, soundboard | 136 | 31 | 7 | 17 | 3 | 194 |
| People, files, games | 130 | 23 | 17 | 54 | 0 | 224 |
| Settings and dialogs | 117 | 36 | 18 | 21 | 8 | 200 |
| **In all** | **726** | **156** | **68** | **152** | **34** | **1136** |

### Built with this inventory

Small things that were absent or wrong and are there now, each a few
lines:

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
- "Copied" is said after copying a code block and an identity key; the
  whole key is a tooltip on the short one in a person's card; an emoji
  says its name on hover; the time of a row says its day on hover.
- Escape puts the soundboard away; a file that is no sound is said to be
  none, not "too large".
- Timing out, kicking or banning has a Cancel button; deleting a text channel asks with
  its `#`; a server from before moderators lets whoever manages it
  invite.
- A game's invitation is written in the sender's language, and "not
  connected" in the window's.

### What is missing, by how much it would be missed

Not counting what is in work (listed after). The tables below have each
of these with where it is in both clients.

1. **Notifications on Windows.** None at all (`desktop.rs`, `show` does
   nothing off Linux). M.
2. **A person's card opens from the list of members only.** Not from a
   message's author or picture, a mention, an ephemeral message, someone
   in a voice channel or a poke; no right click, no card on hover. The
   card has no picture, role, group colours, line of what the person
   does now, "Edit profile" on one's own, or volume. M, the content S
   each.
3. **Pasting a picture or file into the line to write in.** M.
4. **The taskbar icon does not blink** for a join, a direct message, a
   poke, a stream or a leave, and the five switches for it are not in
   the settings. Rune has no call for it at the commit it is held to. M.
5. **A server that stays away is tried for ever.** The web client stops
   after eight tries and says to check the address. Someone kicked or
   banned is connected again by itself, and the reason is a notice of
   six seconds. While a lost connection is tried again there is no "Try
   now"; no state but the ready one offers "Remove from list"; an
   invite that was refused is not said to be invalid; what goes wrong
   when connecting (the server's proof, its version, the address) is
   said in English. S each.
6. **Notices are drawn only under an open channel.** Without one, why a
   call ended or could not start is not seen, and there is no lasting
   "Voice unavailable" with its reason. S and M.
7. **Read marks on a server without `read`** are not kept: every channel
   is unread after each start. M.
8. **An edit or an ephemeral message the server refuses loses what was
   written**; the web client puts it back into the line. M.
9. **Names are not checked** before they are sent (one's own at first and
   later, a channel's, a server's, a group's), and their lengths are
   fixed at 32 and 48 instead of the server's limits. M once, then S.
10. **A game one waits for** shows nothing: not who is at the table, no
    "Leave the table". Why a game ended is said in English. M.
11. **Screens.** What the watchers can show (`screen_codecs`) is not
    followed: someone who cannot show H.264 sees nothing and is told
    nothing (M). The Share button does not look at the `share`
    permission, and the mute button still switches while one is silenced
    (S each). One's own share cannot be opened large and does not say
    who watches; no one button puts all screens on the full screen; the
    controls on a screen do not fade; its mute icon does not show
    deafened.
12. **Servers from before signed actions** (no `act`): channels, the
    name, invites and roles cannot be changed there. `reply`, `mention`
    and `files` are not held to `msg2`. M.
13. **In the chat.** "Jump to present" when only scrolled up (M); a
    selection over several messages copied as "Name (time): text" (M); a
    tag that tells two people of one name apart; the weekday in a day's
    line; "not signed" on a quote whose original fails; `@everyone` and
    `@here` are set from typed text, not from a pick, and lack their
    hints; the list of people to mention does not follow the caret; the
    same file attached twice; the web client's words for an empty or too
    large file; ordinary uploads kept when ephemeral is switched on; how
    long an ephemeral message shows is stepped through, not picked; "filed
    as …"; "Checking…" on a download; long lines of code wrap; a term's
    explanation by keyboard; the topic cannot be selected; the members
    button shows in a conversation between two; sizes, spans and initials
    are written a little differently; no narrow layout (L).
14. **In the settings.** Notifying of reactions to one's messages (M);
    "Show less motion"; an accent half as strong at most as the web
    client's, without its quick picks, preview and hint, and starting at
    a fixed colour; the gate's threshold in eleven steps, not sixty; a
    modifier alone as the key to talk; a key the system refuses is kept
    and the one before lost; "This key cannot be used"; the hint under
    the tones; the link to the source; the page last open; one's own
    picture where the server shown has none; the words for a file that
    is no identity; a share's sound by program is in the share menu
    only; an identity file that cannot be read ends the program without
    a window (M).
15. **In the dialogs.** A channel's settings lack "manage messages", the
    access defaults lack speak and share, "Server default: …" and the
    names of roles; "Only these" with nobody chosen is sent; saving a
    channel always sends name and topic; moving one is two actions; the
    server's settings do not close or save on Enter, show no picture and
    always offer Remove; a group is not made on Enter and has eight
    colours; voice channels that are written in are not in the
    notifications; Enter does not confirm; an invite link is not handed
    out again while it is good, and a refusal is not in the dialog; some
    dialogs are wider than the web client's.
16. **The file browser.** Files cannot be dropped on it; the order cannot
    be turned around; a guest cannot act on other guests' files; no lock
    on a restricted channel, no tooltip with a long name; it opens at the
    first channel, not the one in view; the web client's words for an
    empty or too large file.
17. **The soundboard.** Not lit while a sound plays (M); says nothing
    when it cannot play, and its pads look as if they could; no tooltip
    on the pads past one's places; no volume under 10 %; a sound plays on
    into nothing when one is silenced; eight colours for one's own; a
    dialog that opens leaves it open.
18. **Members and cards, small.** A group colour's name on hover; the
    headings in the facts; the full date on "Member since"; a card stays
    open when its server drops; a players stepper that does not grey at
    its ends.
19. **Notifications, small.** One is shown while the window is in front
    if another channel is in view; the count of mentions rises for an
    unsigned message and for someone blocked; a later one does not
    replace an earlier one of the same message.
20. **Looks.** No "Schatter" over an empty list of servers and no mark
    where the name is asked for; nothing moves while connecting; the
    watch button does not look pressed; a click on a voice channel joins
    at once and a click on the one one is in leaves.
21. **The rest.** Invite and claim codes are not percent-decoded; a
    removed server leaves its "noticed" version in the settings; the
    first name entered does not try again the servers that refused an
    empty one; an imported identity keeps the old one's picture; a
    `server` or `ready` that names another id is logged, not shown.

### In work, and what the tree holds now

1. **Inbox and direct messages with their archive.** No bell, no list,
   no "New message" dialog, no archive (`dm_archive` is not in the core);
   a conversation is started from a member's card only.
2. **Pictures and media in the messages, the picture viewer, the text of
   a voice channel.** Thumbnails show; no audio or video is played; the
   viewer has no zoom, no stepping, no download; a voice channel has no
   text and no stage.
3. **One instance, the tray, zoom, the plain-http rule, the system's
   certificates.** A second start is a second program; the tray is
   Linux only, closing minimises rather than hides and says nothing the
   first time; no zoom; any `http://` address is connected to as typed.
4. **The updater, the changelog, taking over from the Electron app.** A
   newer version is a link that opens in the browser; no changelog;
   nothing is read from the Electron app's profile.
5. **Roles, guests, who reacted, the composer's limit, the audit log.**
   No guests group and no making or unmaking a member; taking a role
   away makes a guest where the server has members; who reacted is a
   count; the line to write in stops at 4000 without saying so; the
   audit log shows two keys as written and a server's own string.
6. **Cases, the collection, skins.** Nothing in the window; the core
   carries the frames.
7. **The settings' pages and keyboard.** The pages are there; arrow keys
   on the tabs and Tab kept inside a dialog are not.
8. **The VA-API encoder.** OpenH264 on the processor only.
9. **Capture on Windows, packaging.** Built, never run on a real
   Windows.


## The Electron shell (`desktop/main.js`, `preload.js`, `update.js`)

Function by function. "n/a" is what only a browser in a window needs.

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Does not start with remote debugging | desktop/main.js:18-22 | — | n/a | no browser inside | |
| `--auto`, `--probe-lock`, `SCHATTER_CLIENT` in development only | desktop/main.js:15-27 | — | n/a | native's test switches are environment variables (`native/README.md`) | |
| Writes its own desktop entry and icon at start (Linux), so that the desktop finds it | desktop/main.js:28-60 | native/src/icon.rs:24-90 (`install`), main.rs:170 | present | | |
| Window icon | desktop/main.js:669 | native/src/icon.rs:91 (`set`), main.rs:214 | present | | |
| Video encoded on the graphics card (VA-API), a switch kept in `encoding.json`, in effect from the next start (`gpuEncoding`, `setGpuEncoding`) | desktop/main.js:62-80, 549-560; preload.js:23-24 | — | in work | no hardware encoder, no switch (VA-API encoder) | L |
| A share's sound on Linux: a sink of its own that the other programs are linked into (`shareAudio`) | desktop/main.js:82-195 | native/src/share_sound.rs | present | | |
| What an earlier, crashed run left of that sink is taken away; and at quit | desktop/main.js:158, 604-610 | native/src/share_sound.rs:125-143 | present | | |
| The programs that play sound, to pick from (`shareSources`, `sharePick`, at most 64 names of 80) | desktop/main.js:98-112, 591-603 | native/src/share_sound.rs, ui/sidebar.rs (share menu); 32 names | present | | |
| A share's sound on Windows: the system's loopback without the app's own sound | desktop/main.js:531-535 | native/crates/audio (WASAPI loopback), tests/loopback.rs | in work | never run on a real Windows (Windows capture) | |
| The page's own origin, CSP, the bridge held to the page's frame (`isOurs`, `fromApp`, `ipc`) | desktop/main.js:197-232, 506-518 | — | n/a | no page | |
| Permissions: microphone, screen, notifications, full screen, clipboard; never a camera | desktop/main.js:234-239, 520-521 | — | n/a | native opens what it uses; it has no camera code | |
| A notification replaces the one before with the same tag; 50 kept for their click | desktop/main.js:241-248, 613-633 | native/src/desktop.rs:52-110 (32 kept for their click) | partial | every notification is a new one (`replaces_id` 0): the same message is never notified twice here, so only the order on the desktop differs | S |
| Notification shown with title (200) and body (500), strings only | desktop/main.js:612-633 | native/src/desktop.rs:52-66 (200, 400, no control characters, body escaped) | present | Linux only; see next row | |
| Notifications on Windows | desktop/main.js:626 (Electron's `Notification`) | native/src/desktop.rs:161-162 (`show` does nothing off Linux) | absent | no notification at all on Windows | M |
| A click on a notification shows the window and opens the server and channel | desktop/main.js:620-624; preload.js:33 | native/src/desktop.rs:120-158, ui.rs:1011-1025 | present | Linux | |
| One instance: a second start shows the window of the first | desktop/main.js:250-262, 485-490 | — | in work | a second start is a second program on the same files | M |
| The tray's words in the person's language (`setWords`, `takeWords`) | desktop/main.js:264-296, 456-460 | native/src/ui.rs:2489 (`tray_words`), desktop.rs:380-396 | present | | |
| Updates itself on the person's word: loads the package, checks size and SHA-256, replaces the AppImage or runs the installer, starts again (`canUpdate`, `loadUpdate`, `installUpdate`, `sweepUpdate`; `update.js`: `newer`, `offerOk`, `intact`, `download`, `placeAppImage`); progress shown | desktop/main.js:298-371, 541-547; update.js; preload.js:25-30 | native/src/offer.rs, ui.rs:2970-3040 (`offer_view`: a link that opens in the browser) | in work | nothing is downloaded or replaced (updater) | L |
| What to share: a menu of the screens, then the windows; under Wayland the desktop's own dialog | desktop/main.js:381-392, 523-539 | native/src/ui/sidebar.rs (share menu), native/crates/video/src/capture.rs:49; portal under Wayland | present | native adds monitors, the pointer and the kind of content to the same menu | |
| Tray icon for each state (not in voice, in voice, muted, deafened) with a dot for unread mentions; tooltip "Schatter: {state}" | desktop/main.js:398-418, 448-466 | native/src/desktop.rs:224-300 (Linux, StatusNotifierItem) | in work | no tray on Windows (tray) | M |
| Tray menu: Show, Mute, Deafen, Leave voice, Quit | desktop/main.js:419-432 | native/src/desktop.rs:248-268 | present | Linux; Mute, Deafen and Leave are greyed outside a call, which the Electron menu does not do | |
| A click on the tray icon hides the window when it is shown, and shows it otherwise | desktop/main.js:433 | native/src/desktop.rs:245 (`activate` → `Ask::Show`) | in work | a click only shows (tray) | S |
| Closing the window keeps the app in the tray, always | desktop/main.js:468-476 | native/src/ui.rs `close_asked`; a setting, `native.tray.keep` | in work | the window is minimised, not hidden (tray) | S |
| The first close says "Schatter keeps running in the tray. Quit from the tray menu." | desktop/main.js:470-476 | — | in work | nothing is said (`core.desktop.tray` is unused; tray) | S |
| Memory let go of after 30 s out of sight and not in voice (`trim`) | desktop/main.js:394-396, 436-447; preload.js:8 | native/src/ui.rs, fetch.rs (400 pictures, 256 MB at most, always) | n/a | | |
| Ctrl+Q quits | desktop/main.js:481 | native/src/ui.rs (`key`, `('q', false)`) | present | | |
| Ctrl + and Ctrl - zoom the window, Ctrl+0 sets it back | desktop/main.js:482-484 | — | in work | no zoom (zoom) | M |
| No application menu in the packaged app | desktop/main.js:494 | — | n/a | | |
| No spell check, so that no dictionary is fetched | desktop/main.js:496-502, 676 | — | present | native has none either | |
| The app's version told to the page | desktop/main.js:540; preload.js:11 | native/src/ui/settings.rs:1609 (About), main.rs:85 (`--version`) | present | | |
| Keys that mute and deafen from other programs; the old key is let go only if the new one was taken; refused ones are named | desktop/main.js:561-589; preload.js:16 | native/src/desktop.rs:400-425, ui/settings.rs (`captured`, `take_keys`) | partial | a key the system refuses is kept in the settings and the one before is lost (settings table) | S |
| The rule for such a key: a letter, digit or F-key with Control, Alt or Super, or an F-key alone | desktop/main.js:563-568 | native/src/desktop.rs:427-470 (`global_name`) | partial | a key that cannot be used is not said to be one (`settings.keys.unusable`) | S |
| The taskbar icon blinks while the window is away (`flash`), and stops when it is focused | desktop/main.js:635-640, 692; preload.js:18 | — | absent | Rune has no call for it at this commit; with it the five switches of the settings (join, direct message, poke, stream, leave) | M |
| The window wears the theme's ground before the page has loaded (`look.json`) | desktop/main.js:642-662 | native/src/main.rs (the theme is read before the window is made) | n/a | | |
| Window 1100 × 760 at first | desktop/main.js:664-666 | native/src/main.rs:183-188 (1400 × 860, at least 720 × 480) | present | neither keeps its size and place between runs | |
| Links open in the system's browser, `http` and `https` only; the window never leaves the app | desktop/main.js:680-691 | native/src/ui/rich.rs:243, ui/markup.rs:756, ui.rs:3014 | present | | |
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
| `send` (v1 and v2 with `meta`) | srv:2302, composer send / retry (srv:2865) / game invitation (app:938) | core/session.rs:393; `Cmd::Say` net.rs:83 | ui/chat.rs:932, 1354, 2935 | present | | |
| `edit` | srv:2874, edit own message | core/session.rs:426; `Cmd::Edit` | ui/chat.rs:801 | partial | A refused edit puts the text back into the composer on the web (srv:1473-1479 `editRefused`); native only shows the server's words as a notice (ui.rs:1888) and the edit is lost | S |
| `delete` | srv:3282, delete message | core/session.rs:483; `Cmd::Delete` | ui/dialogs.rs:516 | present | | |
| `react` | srv:2884, add / take back a reaction | core/session.rs:444; `Cmd::React` | ui/chat.rs:2898, ui/emoji.rs:175 | present | | |
| `reactions_get` | srv:2949, automatic for messages on screen (who reacted, checked) | core/wire.rs:163 (request exists), verified on arrival core/session.rs:1208 | none: no call site in `native/src` | in work | Never asked for; counts stay the server's word, nobody is named | M |
| `history` (newest / before / after / around) | srv:2205, 2220, 2234, 2252: open channel, scroll up, scroll down after a jump, jump to message | core/wire.rs:148 | ui/chat.rs:329, 1163, 1193, 1605, 1632 | present | | |
| `messages_get` | srv:1929, reply previews not in the log | core/wire.rs:159 | ui/chat.rs:718 | present | | |
| `members_get` | srv:1942, names of authors who are not members | core/wire.rs:203 | ui/chat.rs:704 | present | | |
| `read` (reading a channel) | srv:3133, 400 ms after reading | core/wire.rs:166 | ui/chat.rs:440 (`mark_read`) | present | Not debounced (sent per call when the newest changes) | |
| `read` (first sight of a channel at `ready`) | srv:1861: a channel the server has no position for is set read up to its newest and the server told | — | none | present | built with this inventory: on a server with `read` (`first_sight`, ui.rs); without `read` see "Read positions kept locally" | |
| `notify_set` | srv:765, notification level per server / channel | core/wire.rs:170 | ui/dialogs.rs:1500 | present | | |
| `dm_open` | srv:3372, "Message" on a member | core/wire.rs:174 | ui/members.rs:733 | present (in work: inbox/DMs) | | |
| `dm_archive` | srv:3425, archive / unarchive a conversation; also once at `ready` to move a local archive (srv:1894) | **not in core** (`Request` has no such variant; no `archive` anywhere in `core/src` or `native/src`) | none | in work | Request, `Dm.archived`, lists, UI | M |
| `dm_policy` | srv:3433, "anyone may write to me" switch | core/wire.rs:181 | ui/dialogs.rs:1567 | present | | |
| `block` | srv:3429, block / unblock a person | core/wire.rs:177 | ui/members.rs:429 | present | | |
| `poke` | srv:3393, poke from a member's card | core/session.rs:466; `Cmd::Poke` net.rs:194 | ui/members.rs:619 | present | | |
| `set_name` | srv:3148, name changed in settings (app:857) | net.rs:1878 (`Cmd::SetName`) | ui/settings.rs:161, ui.rs:2890 (welcome) | present | | |
| `set_avatar` | srv:3153, picture chosen / removed; also at `ready` where the server has none (app:114) | net.rs:1566 (at online), 1910 (`Cmd::SetAvatar`) | ui/settings.rs:196, 432 | present | | |
| `set_icon` | srv:3157, server picture (server settings) | core/wire.rs:199 | ui/dialogs.rs:2453, ui/settings.rs:202 | present | | |
| `set_card` | srv:1580, picture behind the own card; at `ready` (app:795) | core/wire.rs:303 | none | in work (cases/collection/skins) | No call site | M |
| `case_open` | srv:1586 | core/wire.rs:310 | none | in work | | M |
| `case_wear` | srv:1602 | core/wire.rs:312 | none | in work | | M |
| `case_drop` | srv:1608 | core/wire.rs:317 | none | in work | | M |
| `presence_get` | srv:3184, a member's card open | core/wire.rs:206 | ui/members.rs:211, ui.rs:2193 (every 4 s while the card is open) | present | | |
| `active` | srv:3189, any key or pointer press or speaking, at most every 30 s (app:835-840, App.svelte:49-52, 69) | core/wire.rs:202 (variant exists) | none: `Request::Active` is sent nowhere | present | built with this inventory: on a key or a click, twice a minute at most (`note_active`, ui.rs) | |
| `member_info` | srv:3355, moderation dialog | core/wire.rs:209 | ui/dialogs.rs:149 | present | | |
| `invite_list` | srv:3337, 3319 | core/wire.rs:212 | ui/dialogs.rs:1742, 839 | present | | |
| `bans_get` | srv:3341, 3301, 3306 | core/wire.rs:213 | ui/dialogs.rs:1741, 189, 838 | present | | |
| `audit_get` (with `before`) | srv:3349-3351 | core/wire.rs:214 | ui/dialogs.rs:1743, 1948 | present (in work: audit) | | |
| `acl_get` | srv:3450 | core/wire.rs:220 | ui/dialogs.rs:242, 861 | present | | |
| `files_list` | srv:2693, file browser | core/wire.rs:254 | ui/dialogs.rs:799, 882, 893, 2640 | present | | |
| `file_begin` | srv:2734, each upload (thumbnail, then file) | net.rs:2637 | `Cmd::Upload` ui/chat.rs:1246, 1290 | present | | |
| `file_cancel` | srv:2750, upload failed or aborted | net.rs:2048, 2758 | `Cmd::CancelUpload` ui/chat.rs:1862 | present | | |
| `eph` | srv:2383, ephemeral message | core/session.rs:542; `Cmd::Ephemeral` | ui/chat.rs:2307 | present | | |
| `eph_piece` | srv:2394 | core/session.rs:560; net.rs `eph_next` | automatic | present | | |
| `eph_cancel` | srv:2425, stop sending / dismiss | core/session.rs:571; `Cmd::EphCancel` | ui/chat.rs:2331, 2356 | present | | |
| `sound_add` | srv:3168 | core/wire.rs:257 | ui/soundboard.rs:516 | present | | |
| `sound_update` | srv:3172 | core/wire.rs:264 | ui/soundboard.rs:359 | present | | |
| `sound_delete` | srv:3176 | core/wire.rs:271 | ui/soundboard.rs:384 | present | | |
| `sound_slots` | srv:3180 | core/wire.rs:274 | ui/dialogs.rs:2572 | present | | |
| `voice_join` | voice:1168 | core/voice.rs:872; `Cmd::JoinVoice` | ui.rs:2271 | present | | |
| `voice_sdp` | voice:977 | core/voice.rs:1120 | automatic | present | | |
| `voice_leave` | voice:1241 | core/voice.rs:1009, 1129; `Cmd::LeaveVoice` | ui.rs:1017, 2259, ui/sidebar.rs:661 | present | | |
| `voice_state` | voice:1694 | core/voice.rs:964, net.rs:3274 | ui.rs:2380-2388 | present | | |
| `screen_start` | voice:534, 619, 1001 | core/voice.rs:970, net.rs:2104, 3526, 3599 | `Cmd::Share` ui.rs:2059 | present | | |
| `screen_stop` | voice:575 | core/voice.rs:974, net.rs:2114, 3525, 3737 | ui.rs:2059 | present | | |
| `screen_watch` | voice:637 | core/voice.rs:981, net.rs:2284 | `Cmd::Watch` ui.rs:2313, 2321, 2356 | present | | |
| `table_join` | srv:1638, invite to / join a game | core/session.rs:609; `Cmd::Invite`, `Cmd::JoinTable` | ui/game.rs:221, 248 | present | | |
| `table_leave` | srv:1643 | core/session.rs:618; `Cmd::LeaveTable` | ui/game.rs:137, 154 | present | | |
| `table_send` | srv:1651 | core/session.rs:628 | automatic (the game) | present | | |
| `act` (signed action, wrapper) | srv:3208 | core/session.rs:577-591; `Cmd::Act` net.rs:110 | ui.rs:2434-2449 (`Client::act`) | present | | |
| `act` `leave` | srv:3493 | core/wire.rs:354 | ui/dialogs.rs:523 (menu ui/sidebar.rs:873) | present | | |
| `act` `role` | srv:3260 | wire.rs:355 | ui/members.rs:457, 485 | present (in work: roles/guests) | | |
| `act` `timeout` (set / end) | srv:3287 | wire.rs:359 | ui/dialogs.rs:1693, ui/members.rs:564 | present | | |
| `act` `kick` | srv:3291 | wire.rs:365 | ui/dialogs.rs:1698 | present | | |
| `act` `ban` (until, reason, purge, block_addr) | srv:3294-3300 | wire.rs:370 | ui/dialogs.rs:1702 | present | | |
| `act` `unban` | srv:3305 | wire.rs:381 | ui/dialogs.rs:1817 | present | | |
| `act` `voice_mute` | srv:3310 | wire.rs:384 | ui/members.rs:538 | present | | |
| `act` `voice_kick` | srv:3314 | wire.rs:388 | ui/members.rs:551 | present | | |
| `act` `invite_create` | srv:3244-3248 | wire.rs:394 | ui/dialogs.rs:552 | partial | The web hands out again a link made in this session with the same options that still has over half its time (srv:3229-3257 `invitesMade`); native makes a new invite on every press | S |
| `act` `invite_revoke` | srv:3318 | wire.rs:391 | ui/dialogs.rs:1905 | present | | |
| `act` `channel_create` | srv:3212 | wire.rs:400 | ui/dialogs.rs:571 | present | | |
| `act` `channel_delete` | srv:3216 | wire.rs:406 | ui/dialogs.rs:507 | present | | |
| `act` `channel_update` (name, topic, position) | srv:3437, 3446 | wire.rs:419 | ui/dialogs.rs:2176, 2403, 2413 | present | | |
| `act` `acl_set` | srv:3455 | wire.rs:428 | ui/dialogs.rs:2322, 2352 | present | | |
| `act` `group_create` | srv:3460 | wire.rs:433 | ui/dialogs.rs:2059 | present | | |
| `act` `group_delete` | srv:3464 | wire.rs:445 | ui/dialogs.rs:2003 | present | | |
| `act` `group_member` | srv:3468 | wire.rs:448 | ui/members.rs:507 | present | | |
| `act` `group_update` | not sent by the web either (proto:265-266) | wire.rs:438 | none | n/a | | |
| `act` `server_update` (name) | srv:3220 | wire.rs:453 | ui/dialogs.rs:2485 | present | | |
| `act` `server_update` (invites_by) | srv:3323 | wire.rs:453 | ui/dialogs.rs:1837 | present | | |
| `act` `tables` | srv:3333 | wire.rs:460 | ui/dialogs.rs:2516, ui/game.rs:430 | present | | |
| `act` `cases` (on / group) | srv:1619, 1624 | wire.rs:465 | none | in work | | M |
| `act` `case_gift` | srv:1614 | wire.rs:472 | none | in work | | M |
| `act` `file_move` | srv:2709 | wire.rs:409 | ui/dialogs.rs:612, 626, 662 | present | | |
| `act` `file_delete` | srv:2714 | wire.rs:415 | ui/dialogs.rs:527 | present | | |
| legacy `channel_create`, `channel_delete`, `server_rename`, `invite_create`, `set_role` (unsigned, for servers without `act`) | srv:3198-3201, 3212, 3216, 3220, 3245, 3260 | **not in core** (`Request` has none of them) | native always sends `act`; only "Leave" is hidden without `act` (ui/sidebar.rs:870) | absent | Against a server from before signed actions, creating / deleting channels, renaming, inviting and roles do nothing but an error | M |

#### A2. HTTP endpoints the web client calls

| Frame/endpoint | Web (file:line, user action) | Core/native (file:line) | Native UI control (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|---|
| WebSocket `{base}/ws` | srv:632, 871 | core/session.rs:181 (`Session::connect`) | automatic | present | | |
| `GET /api/info` (the page's own build changed → "reload") | app:241, at start, on every `ready`, every 5 minutes | — | — | n/a | Browser only: the native program is not served by a server | |
| `GET /api/avatar/{hash}` (member pictures, server icon, card picture) | srv:792 (`pictureUrl`), 800, 1562 | fetch.rs:89 (`Wanted::Avatar`) | ui.rs:2228 (`face`), `Cmd::Fetch` ui.rs:2207 | present | The card picture (`cardOf`) is in work | |
| `GET /f/{hash}/{name}?k={file_key}` (thumbnails, originals, media; hashed against the signed hash) | srv:2626, 2635-2644, 2647-2673 | fetch.rs:91-95, net.rs:3028 | `Cmd::Fetch`, `Cmd::Download` ui/rich.rs:569 | present (in work: inline media, image viewer) | | |
| `PUT {ticket url}?at={offset}` (upload in pieces; 201/204/409/404/422 handled) | srv:2764-2786 | fetch.rs:634-673 (`ticket_path`, `send_pieces`) | `Cmd::Upload` | present | Upload error words are the slice of chat/files | |
| `GET /api/file/{file}` (soundboard sound) | components/Soundboard.svelte:67 | net.rs:2510 | `Cmd::PlaySound` ui/soundboard.rs:141, 179 | present | | |
| `/desktop/{file}` (the app's package: link in the notice; Electron loads it itself via `desktop.update`) | proto:85-98 (`desktopOffer`), app:281-296, App.svelte:119-153 | offer.rs:62 (reads `info.native`, same rules) | ui.rs:2972-3030: a notice with a button that opens the address in the browser | in work (updater) | No download, check and restart from inside the program | L |
| game modules (`fetch(URLS[id])`, bundled with the page) | lib/game/session.svelte.ts:60 | bundled in the program (`play.rs`) | — | present | | |
| rnnoise wasm (`fetch(rnnoiseUrl)`) | voice:1740 | built in (`schatter_gate`) | — | present | | |

#### A3. Frames the web client handles

| Frame/endpoint | Web (file:line, what it does) | Core/native (file:line) | Native UI shows the result (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|---|
| `challenge` | srv:1694-1724: version check, server proof, pin check, sends `auth` | core/session.rs:202-227 | status / error screen ui/dialogs.rs:2951 | present | Words differ, see B (errors) | |
| `ready` (first and resync) | srv:1738-1881 | core/session.rs:253, 1069-1082; core/state.rs:277; net.rs:1631; ui.rs:1163-1213, 1498-1503 | everything | partial | `cases`, `cases_group`, `dms[].archived` unused (in work); DMs opened before a resync are not kept | S |
| `error` during login (`invite_required`, `rate_limited`, others, claim tried once) | srv:1079, 1084-1104 | core/session.rs:227, 254; net.rs:1574-1617 | ui/dialogs.rs:2996 (invite field), 3026 (failed) | partial | An invite that was tried and refused is not told apart from none (`core.conn.inviteInvalid` vs `core.conn.inviteOnly`, srv:1086-1092); an empty message has no `core.conn.rejectedLogin` | S |
| `error` after login, by `ref`: message not sent | srv:1472 (`markFailed`) | — | ui.rs:1876-1878 | present | | |
| `error` ref = ephemeral / upload ticket | srv:1424-1431 | net.rs:1755-1767 | ui.rs:1879-1885 | present | | |
| `error` ref = `case_open` | srv:1432-1437 | — | none | in work | | |
| `error` ref = leave act | srv:1438 | — | ui.rs:1886 (`acting.remove`) | present | | |
| `error` ref = table | srv:1439-1443 | net.rs:1682-1693 | game panel | present | | |
| `error` ref = poke | srv:1444-1449 (`people.poke.failed`) | — | ui.rs:1851-1866 | present | | |
| `error` for a reactions fetch (`not_found`, `rate_limited`) | srv:1453-1459 | — | — | in work | | |
| `error` code `kicked` / `banned` | srv:1462-1465: fatal, no reconnect, the server's words stay on the screen | — (frame passed on) | ui.rs:1889: a notice for 6 s; then the connection closes and net.rs:1813-1814 reconnects by itself | partial | Native keeps trying to come back; the reason is gone after six seconds | S |
| `error` ref = jump target | srv:1466-1471 (back to the present) | — | ui.rs:1757-1762 clears `paging` only on `history` | partial | A jump the server refuses leaves the notice only; verify in the chat slice | S |
| `error` ref = edit | srv:1473-1479 | — | notice only | partial | See `edit` in A1 | S |
| `error` ref = invite act | srv:1480-1486 (`inviteError` in the dialog) | — | ui.rs:1886-1890: notice | partial | Shown as a passing notice, not in the invite dialog | S |
| `error` `rate_limited` without ref | srv:1488-1490 (pages stop "loading") | — | ui.rs:1889 notice | partial | `paging` is not cleared (ui.rs:1757 only on `history`), so a refused page may stay "loading"; verify in the chat slice | S |
| `error` ref = `voice_join` / `screen_start` | srv:1493-1497 | net.rs:1699-1721 | voice panel | present | | |
| `error` otherwise → toast | srv:1498 | — | ui.rs:1889 (`say_notice`) | present | | |
| `message` | srv:1946-1989 | core/session.rs:1195; core/state.rs:381 | ui.rs:1550-1621 | partial | Mention count and notification are raised for unsigned messages and (the count) for blocked authors; see B | S |
| `history` | srv:2094-2158 | core/state.rs:396 | ui/chat.rs | present | | |
| `messages` | srv:1198-1209 (previews, each signature-checked) | core/session.rs:1199 (checked) | ui.rs:1763-1776 | present | | |
| `edited` | srv:1210-1245 | core/state.rs:462 | chat rows | present | | |
| `reaction` | srv:1246-1277 (+ `reactedToMine` → inbox, notification) | core/session.rs:1218; core/state.rs:537 | counts in chat | partial | No "someone reacted to your message" (inbox and notification are in work) | M |
| `reactions` | srv:1278, 2981-3020 | core/session.rs:1208 | none | in work | | |
| `deleted` | srv:1303-1320 (signature of the deleter checked) | core/session.rs:1234; core/state.rs:484 | ui.rs:1777-1784 | present | | |
| `purged` | srv:1321-1329 | core/state.rs:500 | chat rows | present | | |
| `read` | srv:1182-1192 | core/state.rs:374 | ui.rs:1622-1626 | present | | |
| `notify` | srv:1193-1197 | — | ui.rs:1785-1792 | present | | |
| `acl` | srv:1113-1116 | — | ui/dialogs.rs:847 | present | | |
| `dm` | srv:1117-1132 | core/session.rs:1192; core/state.rs:354 | ui.rs:1797-1802 | present (in work) | `archived` ignored | |
| `dm_settings` | srv:1133-1136 | — | ui.rs:1793-1796 | present | | |
| `poke` | srv:3403-3416 | core/session.rs:1153 (signature) | ui.rs:1529-1539, 1898-1927; ui/members.rs:628 | present | | |
| `poked` | srv:1140-1145 | — | ui.rs:1540-1549 | present | | |
| `member` (also `gone`) | srv:1281-1291 | core/state.rs:294-309 | member list | present | `card`, `skin` in work | |
| `members` | srv:1292-1294 | core/state.rs:310 | names | present | | |
| `channel` | srv:1355-1373 | core/state.rs:318-337 | sidebar | present | | |
| `channel_deleted` | srv:1374-1390 | core/state.rs:338 | sidebar; ui.rs:1444-1452 picks another channel | present | | |
| `server` | srv:1391-1396 (other id → connection ended, `core.conn.identityMismatch`) | core/session.rs:1083 (`Event::Forged`); core/state.rs:286; net.rs:1641 | name, features | partial | A `server` or `ready` that names another id is dropped and logged (net.rs:1766-1770); the web ends the connection and says why | S |
| `invite` | srv:1397-1402 | — | ui.rs:1816-1822 | present | | |
| `acted` | srv:1295-1302 (leave confirmed; file lists refreshed) | — | ui.rs:1808-1815, ui/dialogs.rs:836, 858 | present | | |
| `invites` | srv:1330 | — | ui/dialogs.rs:817 | present | | |
| `bans` | srv:1333 | — | ui/dialogs.rs:814 | present | | |
| `audit` | srv:1336-1347 | core/session.rs:1242 (verified) | ui/dialogs.rs:820 | present (in work) | | |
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
| `screen_codecs` | srv:1417-1419; voice:971, 1538 | core/wire.rs:1343 parsed, used nowhere | — | absent | Native sends H.264 only and does not follow what the watchers accept (voice slice) | M |
| `voice_closed` | srv:1420 | core/voice.rs:908; net.rs:3825-3830 | voice panel | present | | |
| `table` | srv:1655-1669 | core/session.rs:755; net.rs:1666 | game | present | | |
| `table_data` | srv:1672-1692 | core/session.rs:772; net.rs:1654 | game | present | | |
| `cases` | srv:1506-1515 | core/session.rs:1133 (mended), not used | none | in work | | |
| `case_opened` | srv:1516-1523 | core/session.rs:1148, not used | none | in work | | |

### Table B — app-level behaviour

| Behaviour | Electron/web (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| **Keyboard** | | | | | |
| Any key or pointer press counts as "active" | App.svelte:69 → app:835 | — | present | built with this inventory | |
| Escape closes the open dialog / menu / card | components/Modal.svelte:48, lib/actions.ts:19-28, PersonCard.svelte:346 | ui.rs:2815, 3042-3058 (`cancel`) | present | | |
| Tab kept inside an open dialog | Modal.svelte:25-40 | Rune's focus order; dialogs are overlays (not verified to trap) | partial | Verify in the dialogs slice | |
| Push-to-talk key (key down / up in the window, released on blur) | voice:367-369, 1697 | ui.rs:2805, 2868-2882, 2784 | present | | |
| Global mute / deafen keys outside the window | app:311-315, 345, 355-361 (Electron `setKeys`, `onKey`) | desktop.rs:400 (`keys`), ui.rs:1014-1016, 1023 | present (in work: tray) | | |
| Keys refused by the system are shown | app:249, 313 | ui.rs:1028-1030 | present | | |
| Lightbox keys (arrows, + - 0, Escape) | components/Lightbox.svelte:225-253 | — | in work (image viewer) | | |
| Settings: capturing a key to choose it | components/SettingsDialog.svelte:344 | ui.rs:2802 (`captured`) | present | | |
| Native-only window keys (Ctrl+J/M/D/G/E, Ctrl+Shift+S/W/P/O/G/K, Ctrl+, Ctrl+Tab, Ctrl+PageDown, Ctrl+Q) | none on the web | ui.rs:2821-2857 | n/a | Native has more than the web here | |
| **Title, badge, icon** | | | | | |
| Window / tab title `(N) Schatter` with the mentions waiting | App.svelte:32-34, attention.ts:40-43 | ui.rs:2697-2706 | present | | |
| Title blinks `● New activity` (browser) / taskbar icon flashes (Electron `flash`) on chosen events while unfocused | app:385-399, attention.ts:8-37, `core.attention.title` | — (no `attention`, `flash`, `urgent` in `native/src`) | absent | Triggers join / dm / poke / stream / leave, the five switches in settings (settings.svelte.ts:64, 120), stop on focus; needs a window call from Rune | M |
| Tray / dock unread count (`setUnread(mentionTotal)`) | app:327 | ui.rs:2717 (`desk.show(voice, waiting > 0, …)`) | present (in work: tray) | A dot, not a number, as Electron's tray | |
| Tray shows voice state off / live / muted / deaf | app:322-325 | ui.rs:2708-2717 | present | | |
| Tray words in the language in use | app:329-343 (`core.desktop.*`) | ui.rs:2454-2468 | present | `core.desktop.tray` (the note at the first close to the tray) is not used: ui.rs:2790-2797 minimizes without a word | S |
| Favicon gets a red dot while the microphone or screen is sent | App.svelte:55-59 | — | n/a | The tray carries it | |
| **Notifications** | | | | | |
| Message notification: level `all` → every message, `mentions` → pings and DMs, `none` → nothing; only when notifications are on and the window is not focused | app:402-427 | ui.rs:1567-1599, 1929-1947 | partial | a message of files alone now names them (built with this inventory); native also notifies while the window is focused if another channel or server is in view | |
| Notification title `{author} in {where}`, `#channel · server` / `a direct message · server` | app:410-414 | ui.rs:1576-1594 | present | | |
| Body is the text (200 chars) or, with previews off, "New message" | app:415-417 (`notifyPreview`) | ui.rs:1589-1595, 1932-1936 | present | | |
| Ephemeral message: notified without its text | app:543-565 | ui.rs:1692-1722 | present | | |
| Poke: tone, notification `{name} pokes you · {server}`, body the line or `people.poke.noText` | app:511-537 | ui.rs:1898-1927 (at most one every two seconds) | present | | |
| Reaction to a message of mine: notification if `notifyReactions` | app:449-484, `chat.inbox.reactionNotify` | — | in work (inbox) | | M |
| Click on a notification: window to front, server and channel opened (reaction: jump to the message) | app:421-426, 349-354 (`onOpen`), 477-483 | desktop.rs:119-158 (`ActionInvoked`), ui.rs:997-1012 | present | | |
| One notification per message across tabs (`tag: m.id`) | app:419-420 | one window; `tag` is a counter (ui.rs:1939) | n/a | | |
| Notifications on Windows | Electron `desktop.notify` | desktop.rs:161-162: `show` does nothing off Linux | partial | No notification at all on Windows | M |
| Notification permission asked in the browser | settings | — | n/a | | |
| Bell list (inbox) of mentions, DMs, reactions, pokes; open entry; read all | app:83, 430-443, 487-508 | — | in work | | L |
| **Sounds** | | | | | |
| Tones for someone joining / leaving my voice channel, a share starting | voice:1061-1071, 1870-1911 | ui.rs:1983-2008, net.rs:275-300 | present | | |
| Tone for my own join / leave | voice:424, 1310 | ui.rs:1245-1265 | present | | |
| Poke tone (knocks twice) | app:512 | ui.rs:1908, net.rs:286-292 | present | | |
| Tones for my own mute / unmute / deafen / undeafen | voice:433, 449, 1896-1899 | — (`Tone` has Join, Leave, Stream, Poke only: net.rs:275-281) | present | built with this inventory | |
| `sounds` switch and `cueVolume` gate all tones | voice:1871, 1901 | ui.rs:2010-2023 | present | | |
| Game sounds on / off for the session | app:88, 1057 | ui.rs:2856 (`toggle_game_sound`) | present | | |
| Own soundboard sounds kept on this device (5 MB each) | sounds.svelte.ts:13-86 (IndexedDB) | store.rs:613-683 | present | | |
| **Presence and focus** | | | | | |
| Activity told to the servers (keys, clicks, speaking), at most every 30 s, only with feature `presence` | app:835-840, App.svelte:49-52, srv:3188 | — | partial | keys and clicks are told (built with this inventory); speaking into an open microphone does not count yet | |
| Focus tracking: focus / blur / visibility; "viewing" = focused, this server, this channel, no dialog | app:73, 108-109, 189-201 | ui.rs:2778-2786 (`fronted`), 1488 (`viewing = active && window_visible`), ui/chat.rs:458 | partial | The mention count uses "window visible", reading uses "window active and no dialog": a message arriving in the open channel while the window is visible but not in front is neither counted as a mention nor read until focus comes back | S |
| Mark as read on focus, on selecting a channel, on closing a dialog, on a message arriving in the viewed channel | app:192, 572-575, 671-674; srv:1978, 3144 | ui.rs:2781, ui/chat.rs:405-446, 458 | present | | |
| Not read while looking at an older place after a jump (`moreAfter`) | srv:1978, 2151 | ui/chat.rs:414, 437 (`newer_missing`) | present | | |
| Read position told to the server and to my other devices (`read` both ways) | srv:3114-3136, 1182 | ui/chat.rs:437-445, ui.rs:1622 | present | | |
| Read positions kept locally for servers without `read` (`schatter.read.{id}`) | srv:1837, 1859-1864, 3087-3096, 3122-3125 | — (ui/chat.rs:413 only skips the frame) | absent | On such a server every channel with messages is unread after each start | M |
| First sight of a channel does not flag its whole past unread | srv:1858-1862, 1365-1368 (new channel) | — | present | built with this inventory: on a server with `read` (`first_sight`, ui.rs); without `read` see "Read positions kept locally" | |
| Unread dot per server, mention count per server and in total | srv:737-754, app:376 | ui.rs:342-363, 2698 | present | Unread counts text channels only (voice-channel text is in work); DMs count once per conversation, not per message | |
| A blocked person's messages raise no mention, no notification, no ephemeral, no poke, no reaction notice | srv:1980, 2050, 2498, 3410 | ui.rs:1567 (notification), 1633 (eph), 276 (poke) | partial | The mention count is still raised for a blocked author (ui.rs:1560-1566 has no `blocked` check) | S |
| Blocked list and "who may write to me" kept by the server | srv:1133, 1783 | ui.rs:1171-1172, 1793-1796 | present | | |
| **Connection** | | | | | |
| Reconnect by itself: 1 s doubling to 30 s, ±25 % | retry.ts:19-26, srv:995-1003 | net.rs:1483-1491 | present | | |
| One attempt ends after 15 s | retry.ts:11, srv:882-887 | core `Options` time-outs (`Error::Timeout`), net.rs:1583 | present | | |
| Give up after 8 failures in a row: status `error`, `core.conn.unreachable`, "Try again" | retry.ts:5, srv:995-1001 | — (no count; `retry_later` forever) | absent | Native never stops trying and never says "check the address" | S |
| Failures count starts over only after 30 s of being ready | srv:1745-1751 (`READY_STABLE_MS`) | net.rs:1798-1805 (`STAYED_UP`) | present | | |
| Words while retrying: `{name} cannot be reached. Trying again (attempt {tries} of {limit}).` + "Try now" | ConnState.svelte:55-57 | ui/dialogs.rs:2974-2994 passes only `name` to `sidebar.conn.offline` | present | built with this inventory: `native.conn.offline` | |
| After a lost connection: same offline screen with "Try now" | ConnState.svelte:55 | ui/dialogs.rs:2970-2973: `Reconnecting` shows "Connecting to {name}", no button | partial | No "Try now", no word that it is being tried again | S |
| Back on the network (`online` event): servers given up on are tried again | app:204-207 | — | n/a | Follows from never giving up | |
| "Connecting to {name}" | ConnState.svelte:60-62 | ui/dialogs.rs:2970 | present | | |
| "Add a server to begin" + button | ConnState.svelte:31-33 | ui/dialogs.rs:2954-2962 | present | | |
| "Remove from list" offered on every state but ready | ConnState.svelte:63-68 | — (only the rail's right-click menu, ui/sidebar.rs:889) | partial | No button where the error is shown | S |
| Messages still pending when the connection drops are marked failed (`core.conn.lostMessage`) | srv:990, 2908 | ui.rs:1190-1195 (at the next `Online`, not at the drop) | present | | |
| Message not confirmed in 15 s is marked failed | srv:2308-2314 (`core.conn.noResponse`) | ui.rs:2158-2162 (`core.msg.sendingFailed`) | present | Other words | |
| Sending while not connected: `core.conn.notConnected` | srv:2305 | `Update::NotSent` net.rs:1932-1936 | present | The words are the core's English `Error` text | S |
| **Error and notice words** | | | | | |
| Server proof failed: `core.conn.serverProof` | srv:1701-1703 | net.rs:1613 → `Error::ServerProof` shown as "the server did not prove its key" (core/error.rs:42) | partial | English only, not the shared key | S |
| Protocol version: `core.conn.protocolVersion` (server v, client v) | srv:1695-1697 | `Error::Version` → "the server speaks protocol version N" | partial | English only; does not say what this client needs | S |
| Server key changed: `core.conn.identityChanged` + "Trust the new identity" (danger) | srv:1705-1712, 930-935; ConnState.svelte:51-52 | net.rs:1605-1608, 1835-1843 (`trust`), ui/dialogs.rs:3043-3067 | present | Native also offers "Try again" beside it | |
| Server names another id after the proof: `core.conn.identityMismatch`, connection ended | srv:1731-1736 | core/session.rs:1069-1088 (`Event::Forged`), net.rs:1766 (log) | partial | As A3 `server` | S |
| Bad address / plain HTTP refused: `core.conn.badAddress`, `core.conn.httpsOnly`, `core.conn.httpsOnlyApp`, `core.add.httpsOnly(App)` | srv:867-877, app:680-681, address.ts:54-72 | — | in work (plain-http rule) | Native connects over plain HTTP to any host that is typed with `http://` | M |
| Login refused: the server's message, else `core.conn.rejectedLogin` | srv:1100-1102 | net.rs:1609-1612 | partial | No fallback words for an empty message | S |
| Invite only / invite invalid | srv:1085-1092; ConnState.svelte:34-47 | net.rs:1604; ui/dialogs.rs:2996-3024 | partial | Always "This server is invite-only."; a refused code is not said to be invalid | S |
| `rate_limited` at login: quiet, tried again | srv:1093-1094 | net.rs:1579-1580 | present | | |
| Claim link tried once | srv:1095-1100 | net.rs:1596-1597 | present | | |
| Kicked / banned: stays on the error screen with the server's words | srv:1462-1465 | notice, then reconnecting | partial | As A3 | S |
| My timeout: `timedOutUntil` (composer and invite gating) | srv:708-710 | ui.rs:309-314 | present | Shown in the chat slice | |
| Other server errors: toast with the message, else the code | srv:1498 | ui.rs:1889 (6 s, ui.rs:2178) | present | | |
| Words of an error are cut (500 chars web, 300 bytes native) | frames.ts:476 | core/session.rs:1090-1106 | present | | |
| "This part could not be shown" boundary with "Try again" | App.svelte:62-67, 83-110 | — | n/a | | |
| **Servers** | | | | | |
| Saved list of servers with last known names (`schatter.servers`) | app:19, 161-168, 567-570 | store.rs:483-557 (`server.json`), net.rs:1336 | present | | |
| The page's own origin is always first in the list | app:164-167 | — | n/a | | |
| Add by URL, bare host or invite link; go to it; an existing one gets the invite | app:677-695, address.ts:75-100 | ui/dialogs.rs:375-407, 452-479 | partial | Invite / claim codes are not percent-decoded (ui/dialogs.rs:399-400, its own "shortcut" note; web address.ts:110-114). Without a scheme only `localhost`, `127.`, `10.`, `192.168.`, `[::1]` get `http` (web `privateHost`, address.ts:19-45, knows more: in work with the plain-http rule) | S |
| "That does not look like a server address" (`core.add.notAddress`) | app:679 | ui/dialogs.rs:460 | present | | |
| Remove from list, with confirmation; forgets the pin, read marks, inbox, noticed version | app:698-729, srv:3102-3112 | ui/sidebar.rs:889-893, ui.rs:2118-2128, net.rs:1854-1865, store.rs:557 | present | `prefs.noticed[server]` is not removed (web app:719-722) | S |
| Leave a server (not the owner, needs `act`), then removed | srv:3487-3494, 1296; app:139 | ui/sidebar.rs:870-873, ui/dialogs.rs:523, ui.rs:1808-1814 | present | | |
| Reorder servers | not on the web either | — | n/a | | |
| Active server remembered (`schatter.active`) | app:20, 181-186, 579 | store.rs:581-596, ui.rs:1071 | present | | |
| Last channel per server | in memory only (srv:466-468) | in memory only (`Server::selected`) | present | Neither keeps it between runs | |
| Leaving a DM view goes back to the last text channel (`lastText`) | app:593-603 | — | in work (DMs) | | |
| DM view over all servers (`dmView`, `openDms`, `lastDm`, `dmMentions`, `dmUnread`) | app:81, 612-643; App.svelte:19-28 | DMs listed per server | in work | | L |
| Server icon, cached name while offline | srv:628-630, 799 | ui.rs:256-262 | present | | |
| At most so many servers | none | net.rs:1410-1415 (English literal) | n/a | | |
| **Links and start parameters** | | | | | |
| `#invite=CODE` / `#claim=TOKEN` in the page's address at load (taken, then removed from the address) | app:170-186, address.ts:102-119 | `--address`, `--invite`, `--claim` (main.rs args), ui.rs:977-994 | present | No `schatter://` link or file association on either side | |
| Invite field accepts a code or a whole link | ConnState.svelte:13-19 (`extractInviteCode`) | ui.rs:2499-2512 (`split_code`), ui/dialogs.rs:483-497 | present | | |
| Invite link shape `{base}/#invite=CODE` | srv:3496-3498 | invite dialog | present | Dialog slice | |
| `#specimen` page (dev build only) | main.ts:14-16 | — | n/a | | |
| **Drop, paste, copy** | | | | | |
| Files dropped on the chat are attached | components/Chat.svelte:1018-1019, 576-580 | ui/chat.rs:1494 (`on_drop_files`) | present | | |
| Files pasted into the composer are attached | Chat.svelte:570-574, 1051 | — (no clipboard read in `native/src`) | absent | Rune has `read_clipboard` with images | M |
| Files dropped on the file browser | components/FileBrowser.svelte:277 | not found in ui/dialogs.rs | absent | Files slice | M |
| A copied selection of messages reads `Name (time): text` | copy.ts:46-50, 83-92 | not looked for here (chat slice) | — | Verify in the chat slice | |
| **Persistence between runs** | | | | | |
| Identity (`schatter.identity`) | identity.ts:9, 41-78 | store.rs:410-424 (`identity.json`, the web's export format) | present | | |
| Unreadable identity is kept aside and the person told (`core.identity.setAside*`) | identity.ts:57-70, app:215-223 | store.rs:410-414 + main.rs: the program prints the reason to stderr and exits with 1 | partial | Nothing is overwritten (good), but there is no window and, on Windows release builds, no console to read it in | M |
| Server key pins (`schatter.pins`), set after the first successful login | srv:369, 1757-1762 | store.rs:472-520 (64 kept) | present | | |
| Settings (`schatter.settings`) | settings.svelte.ts:6, 165-206 | store.rs:100-155, 598-611 | partial | Not in native: `attention` switches, `notifyReactions`, `lessMotion` (system only), `dmsFolded` / `archiveFolded` (in work), voice mode `open` as its own setting. Settings slice | |
| Own picture kept for servers joined later (`schatter.avatar`) | app:21, 742, 757-770, 114 | store.rs:688-706, net.rs:1556-1568 | present | | |
| Picture prepared for the strictest connected server | app:759-766 | ui/settings.rs:165-200 (not verified against every server's limit) | partial | Settings slice | |
| Card picture (`schatter.card`) and `syncCard` | app:22, 776-830 | — | in work | | |
| Read marks (`schatter.read.*`) | above | — | absent | above | M |
| Own messages remembered for reaction notices (`schatter.mine.*`) | srv:329, 2003-2045 | — | in work (inbox) | | |
| Inbox (`schatter.inbox`) | inbox.svelte.ts:4 | — | in work | | |
| Local DM archive moved to the server once (`schatter.archived.*`) | srv:1888-1898 | — | in work | | |
| Member list folded (`membersFolded`, old key `schatter.members`) | app:646-654, settings.svelte.ts:8, 170 | store.rs:151 (`members_open`) | present | | |
| Guests list open (`schatter.guestsOpen`) | components/Members.svelte:35-47 | — | in work (guests) | | |
| Recent emoji (`schatter.emoji`) | emoji picker | store.rs:153 | present | | |
| Noticed app version per server (`desktopNoticed`) | app:298-301 | store.rs:121, ui.rs:3032-3038 | present | | |
| Drafts per channel | in memory (Chat.svelte:13) | in memory (ui/chat.rs:364-386) | present | Neither keeps them between runs | |
| Typing indicators | none on the web | none | n/a | | |
| **Features of older servers** | | | | | |
| `has(feature)`; `reply`, `mention`, `files` only together with `msg2` | srv:845-849 | ui.rs:264-266, core/wire.rs:508-510 | partial | No `msg2` rule: a server listing `reply` without `msg2` would be sent `meta` it cannot take | S |
| `act` missing → legacy frames; "Leave" hidden | srv:3198-3202, 3488 | ui/sidebar.rs:870 only | partial | As A1 legacy row | M |
| `mod` missing → no moderation, deleting only as before, invites only for admins | srv:697-705, 721 | ui.rs:305-307, ui/chat.rs:486; `can_invite` ui.rs:316-321 ignores `mod` | present | built with this inventory | |
| `acl` | srv:723, Sidebar.svelte:239, 390, 460 | ui/chat.rs:479, 1021; ui/sidebar.rs:165, 781 | present | | |
| `read` | srv:1860, 3122 | ui/chat.rs:413, ui/sidebar.rs:792 | partial | No local fallback (above) | M |
| `presence` | srv:3184, 3189 | ui/members.rs:208, ui.rs:2189 | present | | |
| `avatar` | srv:3153 | net.rs:1556, 1907 | present | | |
| `react`, `edit`, `reply`, `mention`, `eph`, `files`, `sound`, `poke`, `dm`, `table`, `table_switch` | Chat / Sidebar / PersonCard / GameMenu | ui/chat.rs:482-484, 852-868, 1907; ui/sidebar.rs:166, 591, 754; ui/members.rs:238-239; ui/game.rs:51-430 | present | | |
| `voice_text`, `archive`, `card`, `cases`, `cases_switch`, `regular` | srv:674, 1869, 1579, 1552, 1557, 857 | not asked anywhere in `native/src` | in work | | |
| `codecs` | voice:971, 1538 | — | absent | Voice slice | M |
| Limits the server states (`limits.*`) with fallbacks for older servers | proto:604-617 (`limitOf`), srv:804, 1571 | core/wire.rs:513-570, net.rs:1634 | present | | |
| Games switched off while at a table / a game: said and ended | app:123-133 | net.rs:1637-1650 | present | Words are English literals (net.rs:537, 1673, 1793, 1855) though `games.ended.off/closed/lost/removed` exist | S |
| **Versions and updates** | | | | | |
| "A new version of this page is ready" + Reload / Later | app:226-246, App.svelte:155-161 | — | n/a | Browser only | |
| Desktop app: a connected HTTPS server offers a newer version → notice, link, Dismiss (remembered per server) | app:252-270, 298-301; App.svelte:138-153; proto:72-107 | offer.rs, ui.rs:2961-3038 | present | | |
| Desktop app: Update → loading with per cent → "Restart" / "Later" / failed | app:278-296, 346-348; App.svelte:119-137 | — | in work (updater) | | L |
| Browser: offer of the server's desktop package (`homeOffer`) | app:303-308 | — | n/a | | |
| Changelog | lib/changelog.ts, components/Changelog.svelte (settings) | — | in work | | |
| **Onboarding and identity** | | | | | |
| First run: ask for a name; nothing connects before there is one | App.svelte:71-72, components/Welcome.svelte, app:213, 369-373, 849-860 | ui.rs:2607-2609, 2884-2932 | partial | (1) No check of the name before it is taken: the web says `core.name.empty/long/invisible` (util.ts:153-164, proto:720-730) and holds the field to the least any server allows (app:843-846); native caps at 32 and takes anything. (2) Native connects to saved / given servers at once, also without a name (net.rs:1336); a new member with an empty name is refused, and entering the name does not try again (`Cmd::SetName`, net.rs:1867-1882, only renames on open sessions) | S |
| Identity made on first start | identity.ts:26-30, 76-78 | store.rs:416-420 | present | | |
| Rename everywhere | app:849-860 | ui/settings.rs:153-162, net.rs:1867-1882 | partial | No local check; `my_name` is changed at once even when a server then refuses | S |
| Import identity: every server reconnected, voice left, name kept if the file has none | app:1064-1089, identity.ts:89-104 | ui/settings.rs:241-272, net.rs:1885-1903 | partial | The picture kept for the old identity is not dropped (web app:1068-1071): `self.avatar` stays and is sent under the new key to any server that has none (net.rs:1556-1568) | S |
| Export identity | identity.ts:84-87 | ui/settings.rs:213-237 | present | | |
| Migration from the Electron app | — | — | in work | | |
| **Layout and look** | | | | | |
| Member list folds away and stays so | app:646-654; App.svelte:78 | `prefs.members_open`, ui.rs:2610-2621 | present | | |
| Narrow window: navigation and members as drawers with a veil | App.svelte:113-115, 231-280; app:75 | window is at least 720 wide (main.rs `min_size`) | n/a | | |
| Theme and accent follow the settings and the system | App.svelte:38-42 | ui.rs:1106-1127, 2645-2661 | present | | |
| Less motion from the settings | App.svelte:45-47 | system setting only (ui.rs:2592, 2632-2640) | partial | No switch of its own (settings slice) | S |
| Update / notice bar at the top | App.svelte:119-161 | ui.rs:2972 (above the chat) | present | | |
| Pokes shown as cards (4 at once) | srv:360, 3414; components/Pokes.svelte | ui/members.rs:628 | present | | |
| "Pick a conversation" / "No conversations" in the DM view | App.svelte:97-98 | — | in work | | |
| News of new cases | app:657-669 | — | in work | | |
| **Games (app level)** | | | | | |
| Hot-seat game in the window | app:889-919 | ui/game.rs (`toggle_game`, Ctrl+Shift+P) | present | | |
| Invite to a table, join, wait for seats, start when full, watch | app:922-1032 | ui/game.rs:216-248, net.rs:1666-1680 | present | | |
| Table ends when the connection is lost / server removed / tables switched off / table closed | app:118-133, 714, 979-985 | net.rs:1793, 1855, 1637-1650, 1673 | present | English literals (above) | S |
| Invitation message text `games.invitationText` | app:938-942 | ui/game.rs:221 (`Cmd::Invite`) | present | Not compared word for word | |
| **Bounds on what a server can make the client keep** | | | | | |
| Frame size, members, channels, DMs, former names, log length, logs kept, reactions, pokes, tables, ephemeral bytes | srv:153-167, 342-394 | core/session.rs, core/state.rs, ui.rs (`MAX_*`, `EPH_*`) | present | The web's numbers are stated to be the core's (srv:331-334) | |

## Inventory: chat slice (Svelte client vs native client)

Verified in code on branch `claude/native-inventory`; nothing taken from `native/RELEASE.md` or READMEs.
Paths: Electron side is under `client/src/` (`components/…`, `lib/…`), native side under `native/src/` (`ui/chat.rs` is written `chat.rs`, `ui/rich.rs` `rich.rs`, `ui/markup.rs` `markup.rs`, `ui/emoji.rs` `emoji.rs`, `ui/dialogs.rs` `dialogs.rs`, `ui/time.rs` `time.rs`, `ui/parts.rs` `parts.rs`, `ui/members.rs` `members.rs`; `ui.rs`, `net.rs`, `fetch.rs` are in `native/src/`).
Status: **present**, **partial**, **absent**, **in work** (another session is building it; the current state is still described).
Size: S (under ~50 lines, certain), M, L. `-` where nothing is to do.

Not in the Svelte slice at all (so no rows): typing indicators, an unread divider, pins, message search, threads, per-message context menus (the Svelte chat has only the hover toolbar), sounds played by the chat view. The read marker (`read` frame) is sent from `lib/server.svelte.ts`, outside this slice; native sends it from `chat.rs:405-446`.

### Chat.svelte: header

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Title with `#` (channel) or `@` (DM) glyph and name | Chat.svelte:708-713 | chat.rs:1415-1437 | present | | - |
| Voice channel title with speaker glyph; the written chat of a voice channel (`VoiceStage` above, edge text `chat.startVoice`) | Chat.svelte:709-710, 731, 746 | chat.rs:1425 (only `#`/`@`), 501 (only `chat.start`); `next_channel` lists text channels only (394) | in work | No speaker glyph, no `chat.startVoice`; voice-channel text chat is being built elsewhere | - |
| Topic after the title, selectable for copying | Chat.svelte:714 | chat.rs:1438-1444 (cut to 200, truncated) | partial | Topic cannot be selected/copied | S |
| Navigation drawer button (`chat.nav.open`), only at widths ≤ 760 px | Chat.svelte:705-707, 1545-1548 | none | absent | Native has no narrow layout/drawer at all | L |
| Notifications bell (`Inbox`) | Chat.svelte:716 | none (no `chat.inbox.*` use in native) | in work | Inbox is being built elsewhere | - |
| Games menu button (not in voice channels) | Chat.svelte:717 | chat.rs:1383, 1445 | present | (other slice) | - |
| Members toggle (`chat.members.toggle`, tooltip `chat.members`), hidden in DMs | Chat.svelte:718-728 | chat.rs:1446-1453 | partial | Shown in DMs too | S |
| Watched screens and a game panel above the messages | Chat.svelte:732-738 | chat.rs:1481-1482, 1500-1501 | present | (other slices) | - |

### Chat.svelte: message list

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| List announced as a log, `chat.log` ("Messages in {label}") | Chat.svelte:740 | chat.rs:1457-1478 (no role/label) | absent | Accessibility name of the list | S |
| Start of channel: `chat.start` | Chat.svelte:746 | chat.rs:497-505 | present | | - |
| Start of DM: `chat.dm.notice` | Chat.svelte:744 | chat.rs:498-499 | present | | - |
| Loading mark while a page is fetched (`chat.loading`) | Chat.svelte:748-749 | chat.rs:1538-1543, 1560-1564 (the word "Loading" in the Older/Newer row) | present | Text, not the breathing dot | - |
| Day separators: Today / Yesterday / written-out date with weekday | Chat.svelte:64-68, 756-758; util.ts:168, 320-326 | chat.rs:549-553; time.rs:68-78, 91-101 | partial | Date has no weekday ("24 November 2026" vs "Tuesday, 24 November 2026") | S |
| Grouping: new head on new day, other author, > 5 min gap, or after an ephemeral message | Chat.svelte:43, 64-68 | chat.rs:187, 257-259, 546, 550-555 | present | | - |
| Avatar in the gutter of a head row | Chat.svelte:776-778 | chat.rs:2643-2654 | present | | - |
| Click on avatar opens the person's card | Chat.svelte:776 (`use:person`) | none; the card (`MenuKind::Member`) is opened only from the member list, members.rs:196-213 | absent | No way from a message to its author's card | M |
| Author name; click opens the person's card (underline on hover) | Chat.svelte:784, 1387-1399 | chat.rs:2689-2694 (plain text) | partial | Name is not pressable | M |
| Namesake tag: start of key beside the name, tooltip `people.sameName` | Chat.svelte:785-787; server.svelte.ts:836 | none (`people.sameName` unused in native) | absent | Two people of one name cannot be told apart in the log | S |
| Time beside the name, tooltip with full date and time | Chat.svelte:788; util.ts:167-172, 313 | chat.rs:643-644, 2695-2701; time.rs:20-36, 81-83 | present | Full form has no seconds | - |
| Full date/time tooltip on the text of follow-on rows | Chat.svelte:805 | chat.rs:2655-2663 (clock shown in the gutter on hover, no date) | present | built with this inventory | |
| Reply quote line: "Name: text" (140 chars, marks stripped, spoilers masked) or files label | Chat.svelte:339-345, 791-796; markup.ts:271-283; files.ts:164-173 | chat.rs:579-614, 2665-2680; markup.rs:558-583; chat.rs:2578-2591 | present | | - |
| Click on quote jumps to the original (history `around`) | Chat.svelte:792 | chat.rs:2675-2678, 1127-1183 | present | | - |
| Quote of a deleted message: `chat.preview.deleted` | Chat.svelte:342 | chat.rs:602 | present | | - |
| Quote of a message whose signature fails: `chat.preview.unsigned` | Chat.svelte:343 | chat.rs:584-601 (no look at `verified`; key unused) | absent | An unverified original is quoted as if it were good | S |
| Quote not loaded yet: "…" and fetched (`messages_get`) | Chat.svelte:341 | chat.rs:603-608, 708-723 | present | | - |
| Message of a blocked person folded (`chat.blocked`), click shows it | Chat.svelte:797-801, 806 | chat.rs:668-669, 2704-2714 | present | | - |
| "(edited)" mark with tooltip `chat.editedAt` | Chat.svelte:809-811 | chat.rs:647-650, 2731-2737 | present | On a line of its own | - |
| Long message (> 1200 chars or > 16 lines) clamped, `chat.showMore` / `chat.showLess` | Chat.svelte:285, 804, 813-817 | chat.rs:196-197, 241-253, 2947-2965 | present | Cut, not faded | - |
| Game invitation in a message | Chat.svelte:819 | chat.rs:675-679, 2727-2729 | present | (other slice) | - |
| Reaction chips: emoji and count, own ones pressed, click toggles (`react` frame) | Chat.svelte:820-836 | chat.rs:653-658, 2739-2757, 2893-2905 | present | | - |
| Reaction chips inert without `react` permission, when timed out or offline | Chat.svelte:289, 830 | chat.rs:481-482, 2753-2755 | present | | - |
| Reaction tooltip: who reacted (names, `chat.reactionMore`), `chat.reactionUnchecked` and dashed look until checked; `reactions_get` for the rows on screen | Chat.svelte:143-184, 825-826, 1267-1275 | chat.rs:2746 (tooltip is the count); `Request::ReactionsGet` exists in core/src/wire.rs:163 but is never sent | in work | Who reacted, checked/unchecked state | - |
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
| The same line when merely scrolled up ≥ 64 px with everything loaded (scrolls to the end) | Chat.svelte:93-101, 405-407, 908 | none | absent | No "away" tracking of the scroll offset | M |
| Ephemeral messages stand among the others by server time | Chat.svelte:59-72, 753-755, 888-890 | chat.rs:530-548, 684 | present | | - |
| Copying a selection over several messages gives "Name (time): text" per message (`copy.ts`) | Chat.svelte:107-141; copy.ts:15-92 | rich.rs:379 (each message is its own `selection_group`; no prefix) | absent | A selection cannot span messages; no "Name (time):" form | M |
| Row background on hover | Chat.svelte:1360-1362 | chat.rs:2631 | present | | - |

### Chat.svelte: composer and footer

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Placeholder `chat.composer.placeholder` ("Message #name") | Chat.svelte:1063 | chat.rs:1668, 1915 | present | | - |
| Placeholder in ephemeral mode: `chat.eph.placeholder` | Chat.svelte:1063-1064 | chat.rs:1668 (always the ordinary one; key unused) | present | built with this inventory | |
| Dashed outline of the composer in ephemeral mode | Chat.svelte:1015, 1481-1484 | chat.rs:1956-1964 (accent ring only) | absent | Cosmetic; the timer icon turns accent instead | M |
| Line grows with the text (to 200 px / 8 lines), then scrolls | Chat.svelte:444-454 | chat.rs:1910-1945 | present | | - |
| Composer focused when a channel opens | Chat.svelte:439-442 | chat.rs:303, 309 | present | | - |
| Enter sends, Shift+Enter breaks the line | Chat.svelte:658-660 | chat.rs:1921-1925 | present | | - |
| Escape gives up an edit or a reply | Chat.svelte:661-664 | ui.rs:2815, 3042-3057 | present | | - |
| Arrow Up in an empty line edits one's last message | Chat.svelte:665-672 | chat.rs:1064-1079, 1930-1933 | present | | - |
| Mention list on `@…` (feature `mention`): up to 8 members, prefix first, online first, by name | Chat.svelte:204-233, 949-970 | chat.rs:973-1036, 1869-1899 | present | | - |
| `@everyone` / `@here` offered with `mention_everyone` (or moderator without `acl`), each with its hint (`chat.mention.all`, `chat.mention.here`) | Chat.svelte:217-222, 963-965 | chat.rs:1016-1028, 1879-1885 | partial | The two hints are not shown (keys unused) | S |
| Start of key shown beside every member in the list | Chat.svelte:961-962 | chat.rs:1873-1883 (namesakes only) | partial | Cosmetic | S |
| Mention list keys: Up/Down move, Enter/Tab take, Escape closes | Chat.svelte:640-656 | chat.rs:1921-1938, 1064-1086; ui.rs:2818-2820, 3043 | present | | - |
| Mention list: click takes, focus stays in the line | Chat.svelte:957-958 | chat.rs:1889-1896 | present | | - |
| List follows the caret (click, arrows, Home/End) and closes on blur | Chat.svelte:1052-1057 | chat.rs:1917-1920 (on text change only) | partial | Not re-evaluated when only the caret moves; not closed on blur | M |
| Picked names sent as `<@key>`, `at` list; `all` / `here` only when picked from the list | Chat.svelte:249-264, 586, 619 | chat.rs:169-180, 868-893 | partial | `all`/`here` are set whenever the text contains "@everyone"/"@here", picked or not, permitted or not (chat.rs:887-892) | S |
| Draft kept per channel while the program runs | Chat.svelte:13, 423-437 | chat.rs:364-386 | present | | - |
| Edit mode: `chat.editing` bar with cancel; the draft comes back afterwards | Chat.svelte:299-317, 927-931 | chat.rs:1088-1124, 1742-1750 | present | | - |
| Edit saved (`edit` frame), mentions turned back into names for editing | Chat.svelte:266-273, 609-612 | chat.rs:790-813, 1101-1112; net.rs:1943-1956 | present | | - |
| An edit the server refuses comes back into the composer with what was typed | Chat.svelte:326-337; server.svelte.ts:1478 | net.rs:1950-1953 (a notice only) | partial | Typed text is lost; only the server's error is shown | M |
| Reply bar `chat.replying` with `chat.notify` checkbox (feature `mention`, not for oneself) and cancel | Chat.svelte:932-939 | chat.rs:1751-1783 | present | | - |
| Reply pings the author unless unticked | Chat.svelte:616 | chat.rs:851-866 | present | | - |
| Notice line for errors, gone after 5 s | Chat.svelte:696-701, 941-943 | chat.rs:1692-1699; ui.rs:2174-2181 (6 s) | present | built with this inventory: also shown where one may only read; without an open channel see the sidebar table | |
| Timed out: `chat.timedOut` with the time, composer hidden | Chat.svelte:687-694, 944-948, 1016 | chat.rs:1409, 1658-1663 | present | | - |
| Read only: `chat.readOnly`, composer hidden (permission `send`) | Chat.svelte:971-973, 1016 | chat.rs:1397, 1664-1666 | present | | - |
| `chat.message.tooLong` when over the limit | Chat.svelte:587-590 | chat.rs:843-846, 2265-2268 | present | | - |
| Length limit from the server (`limits.content`) on the field, and a counter of what is left below 400 | Chat.svelte:279, 1062, 1067-1069 | chat.rs:1918, 843 (fixed 4000; no counter) | in work | Server's limit and the counter | - |
| Send button once there is text or a file; disabled with tooltip `chat.waitingFiles` during uploads | Chat.svelte:485, 1070-1081 | chat.rs:829-838, 1998-2004 | present | Says `chat.waitingFiles` as a notice on send instead of disabling | - |
| Attach button (`chat.attach`): permission `attach`, feature `files`, upload limit, not in DMs, not while editing; several files | Chat.svelte:480-484, 1021-1036 | chat.rs:1398-1408, 1365-1374, 1966-1972 | present | | - |
| Files dropped onto the composer | Chat.svelte:576-580, 1018-1019 | chat.rs:1494-1498 (anywhere on the chat) | present | | - |
| Files pasted from the clipboard into the composer | Chat.svelte:570-574, 1051 | none (no paste handler; Rune has `on_paste_content`) | absent | Pasting a picture or file | M |
| `chat.filesMost` at the files-per-message limit | Chat.svelte:531-534 | chat.rs:1215-1228, 895-902 | present | | - |
| Empty file refused with `chat.file.empty` | Chat.svelte:535-538 | fetch.rs:374-376 → the chip reads "empty" | partial | English word in a failed chip, not the sentence | S |
| Too large refused with `chat.file.tooLarge` ({name}, {size}) | Chat.svelte:539-542 | fetch.rs:377-379 → the chip reads "too large" | partial | Same | S |
| Same bytes attached twice: dropped with `chat.file.duplicate` | Chat.svelte:553-557 | none for the composer (only folder uploads, chat.rs:1329-1331; `Update::Upload` in ui.rs:1326-1331 does not compare) | absent | The message then fails as a whole | S |
| Upload chip: name, progress, size when done, error | Chat.svelte:993-1004 | chat.rs:1790-1799, 1831-1851 | present | Percent and "✓" for bar and size | - |
| Chip: spoiler checkbox (`chat.spoiler`) | Chat.svelte:1005 | chat.rs:1852-1857 | present | | - |
| Chip: remove (`chat.file.remove`), stops the upload | Chat.svelte:565-568, 1006-1008 | chat.rs:1858-1863 | present | | - |
| Pictures lose their location data; thumbnail of 480 px / 64 kB | files.ts:6-113, 243-270 | fetch.rs:368-430, 496-; chat.rs:1251 (`prefs.strip_location`) | present | | - |
| Files waiting are dropped when the channel is left | Chat.svelte:496-504 | chat.rs:1831-1835 (kept per channel) | present | Differs: they wait in their channel | - |
| Ephemeral toggle (`chat.eph.toggle`; feature `eph`, not while editing) | Chat.svelte:479, 1037-1049 | chat.rs:1907, 1973-1988; also Ctrl+E, ui.rs:2836-2847 | present | | - |
| Toggling ephemeral stops and drops ordinary uploads | Chat.svelte:487-494 | chat.rs:1982-1986 (clears only ephemeral picks) | partial | Ordinary chips stay listed in ephemeral mode and are not cancelled | S |
| Ephemeral bar: `chat.eph.mode` / `chat.eph.modeDm` | Chat.svelte:913-916 | chat.rs:1701-1714 | present | | - |
| "Shown for" select: 1 min, 10 min (default), 1 h, 1 day | Chat.svelte:471-477, 917-924 | chat.rs:146-151, 1715-1729 | partial | A press steps to the next value; no list to choose from | M |
| Cancel ephemeral mode | Chat.svelte:925 | chat.rs:1732-1740 | present | | - |
| Ephemeral file chips: name, size, spoiler, remove | Chat.svelte:974-992 | chat.rs:1801-1829 | present | | - |
| Ephemeral files: count limit, empty file, `chat.eph.tooLarge` for the sum | Chat.svelte:506-524 | chat.rs:2214-2256 | present | | - |
| Ephemeral attach allowed by `limits.eph_files` and `attach` (always in DMs) | Chat.svelte:481-482 | chat.rs:1398-1401 | present | | - |
| Ephemeral send (`eph` frames with ttl, no pings) | Chat.svelte:592-608 | chat.rs:2260-2318 | present | | - |
| Ephemeral refused: text and files come back into the composer, with a notice | Chat.svelte:594-602 | ui.rs:1400-1406, 1865-1880 (the item is marked failed in the list) | partial | What was typed is not put back | M |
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
| Code block "Copy" button on hover | Rich.svelte:20-22, 53 | rich.rs:414-431 | present | built with this inventory: says "Copied" | |
| Long code lines scroll sideways | Rich.svelte:89-101 | rich.rs:407-410 (wrapped) | partial | Lines wrap | M |
| Quote lines `> ` | markup.ts:262-266; Rich.svelte:55-56, 69-74 | rich.rs:386-395 | present | | - |
| Bare http(s) addresses become links (word start, trailing punctuation off, taken whole) | markup.ts:49-125 | markup.rs:76-190 | present | | - |
| Link opens outside the app | Rich.svelte:25-29 | rich.rs:205-211, 240-244; markup.rs:245-268 | present | | - |
| Link drawn left-to-right and isolated; non-ASCII host shown as `xn--…` | Rich.svelte:27; markup.ts:132-146 | rich.rs:72-89; markup.rs:210-240 | present | | - |
| Mention `<@key>` shown as @Name (first 8 of key if unknown); own mention highlighted | Rich.svelte:30-34, 122-135 | rich.rs:90-104, 179-182 | present | | - |
| Click on a mention opens that person's card | Rich.svelte:33-34 | none | absent | Same missing way to the card as from the author | M |
| `\|\|spoiler\|\|` covered, click shows | Rich.svelte:37-47, 137-154 | rich.rs:127-142, 183-200, 245 | present | | - |
| Spoiler reachable by keyboard (Enter/Space), named `chat.spoiler.press` | Rich.svelte:40-46 | rich.rs:232-238 (role "button", no name; key unused) | partial | No accessible name; keyboard reveal not verified | M |
| One-line plain text for previews (spoilers as ▒▒▒) | markup.ts:271-283 | markup.rs:558-583 | present | | - |

### Term.svelte and T.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Term with explanation on hover; pointer may move onto the box | Term.svelte:49-52, 43-62 | rich.rs:253-354 | present | | - |
| Explanation opens on keyboard focus, click or tap; Escape closes only it | Term.svelte:29-36, 54-62 | rich.rs:330-353 (hover only) | partial | No focus/click opening, no Escape | M |
| Dotted underline | Term.svelte:5-6 (controls.css) | rich.rs:323-325 (solid; noted there as a shortcut) | partial | Cosmetic | M |
| Box kept inside the window; above the term where there is no room below | Term.svelte:17-26 | rich.rs:290-299 (clamped, never flipped above) | partial | No flip above | M |
| Sentence with a marked place (`<link>…</link>`) drawn by the caller | T.svelte:1-17 | i18n.rs:135 (`parts`), used at chat.rs:1680-1688 | present | | - |

### Attachments.svelte and lib/files.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Up to 10 files of a message's signed meta, validated (hash, name, size, no doubles) | files.ts:142-158 | chat.rs:2549-2575 (up to 20, hash checked, name made safe; no check for doubles or size ≥ 1) | present | Slightly different bounds | - |
| File no longer on the server: `chat.file.removed` | Attachments.svelte:101-102 | rich.rs:443-449 | present | | - |
| Picture shown inline from its thumbnail, box ≤ 400×300 in its shape | Attachments.svelte:95, 108-124 | rich.rs:452-476; chat.rs:734-742 | present | Thumbnail is shown now; inline media is in work elsewhere | - |
| "Loading" / error text in the picture box | Attachments.svelte:117-123 | rich.rs:471-476 (empty box) | in work | No loading or failure text | - |
| Click on a picture opens the viewer (`chat.file.open`) | Attachments.svelte:109-116, 178-180 | rich.rs:470, 485-496; dialogs.rs:2917-2946 | in work | Opens a plain dialog (see Lightbox) | - |
| Spoiler cover over a picture, click shows, remembered for the session | Attachments.svelte:4, 104-107, 169-171 | rich.rs:450-451, 477-490 | present | | - |
| Spoiler cover over a file tile | Attachments.svelte:104-107, 169-171 | rich.rs:521-525 (name replaced by "Spoiler") | present | built with this inventory: a press uncovers the name | |
| File tile: icon, name, size, download button (`chat.file.download`) | Attachments.svelte:134-164 | rich.rs:498-541, 549-578 | present | | - |
| "filed as {name}" where the server holds it under another name | Attachments.svelte:138; files.ts:239-241 | none (`m.files` used only for "removed", chat.rs:2559) | absent | | S |
| Download saves what was checked against the signed hash | Attachments.svelte:82-93; files.ts:192 | net.rs:3032-3055 (sha-256 held to the hash, up to 2 GiB) | present | | - |
| File over 64 MB: marked `chat.file.unchecked` with tooltip, fetched straight from the server | Attachments.svelte:52, 143-145, 152-161 | net.rs:678, 4486 (always checked; nothing over 2 GiB) | present | Not needed: native checks every download | - |
| "Checking…" on the tile while it is fetched | Attachments.svelte:141-142 | none; only `native.saved` at the end (ui.rs:1423-1426) | partial | No sign that a download is under way | M |
| Failure shown under the tile | Attachments.svelte:165 | ui.rs:1423-1426 (notice "name: reason", reason in English from net.rs:3050-3052) | partial | English, in the notice line (which read-only channels do not draw) | M |
| Play button for sound and film up to 64 MB, checked, played inline (`chat.file.play`) | Attachments.svelte:53, 75-80, 128-133, 146-150; files.ts:230-232 | native/src/film/, native/src/ui/film.rs, native/src/ui/rich.rs (`files`) | present | films of H.264 only (VP8/VP9/AV1/HEVC are a download), a sound up to 16 MiB and 180 s, one file at a time | - |

### Lightbox.svelte

Native today: `Dialog::Picture` (dialogs.rs:2917-2946): the name as title, a close button, the original (checked against its hash, ≤ 64 MB, fetch.rs:73, 82) fitted into 860×620, "Loading" or `core.picture.notRead`. Escape or a press beside it closes (dialogs.rs:1238-1240).

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Full-window viewer with name | Lightbox.svelte:255-259 | dialogs.rs:2917-2946 | in work | A panel, not the whole window | - |
| Size and "i of n" (`chat.viewer.position`) | Lightbox.svelte:260-265 | none | in work | | - |
| Zoom out / in buttons (`chat.viewer.zoomOut`, `zoomIn`), scale button that fits (`chat.viewer.scale`, `fit`) | Lightbox.svelte:117-118, 268-276 | none | in work | | - |
| Download (`chat.file.download`) | Lightbox.svelte:277-279 | none | in work | | - |
| Open in browser (`chat.file.openOriginal`) | Lightbox.svelte:280-284 | none | in work | | - |
| Close button (`common.close`) | Lightbox.svelte:285-287 | dialogs.rs:1267-1285 | present | | - |
| Previous / next buttons through the pictures of the message | Lightbox.svelte:120-123, 326-333 | none | in work | | - |
| Keys: Escape closes; ←/→ step; `+`/`=` in, `-`/`_` out, `0` fit; Tab kept inside | Lightbox.svelte:205-241 | Escape only (ui.rs:3051-3052) | in work | | - |
| Wheel zooms at the pointer | Lightbox.svelte:189-201 | none | in work | | - |
| Drag moves a zoomed picture; two fingers pinch | Lightbox.svelte:143-168 | none | in work | | - |
| Double click/tap toggles zoom; a tap beside the picture closes | Lightbox.svelte:170-187 | press beside closes (dialogs.rs:1238-1240) | in work | | - |
| Thumbnail shown while the original loads; "Loading" / error text | Lightbox.svelte:60-90, 321-325 | dialogs.rs:2938-2944 (text only) | in work | | - |
| Focus goes back to where it was | Lightbox.svelte:243-250 | not verified | in work | | - |

### EmojiPicker.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Floating picker at the foot on the right | EmojiPicker.svelte:61, 87-98 | emoji.rs:136-141; dialogs.rs:1221-1247 | present | | - |
| Search field, focused at once (`chat.emoji.search`) | EmojiPicker.svelte:62-71 | emoji.rs:54-56, 142-159 | present | | - |
| Search by all words of the name, at most 120 hits | EmojiPicker.svelte:38-45 | emoji.rs:69-70, 119-125 | present | | - |
| `chat.emoji.none` when nothing fits | EmojiPicker.svelte:75 | emoji.rs:126-127 | present | | - |
| Top row: the 16 used last, filled up with eight quick ones | EmojiPicker.svelte:14-15, 35-36, 77 | emoji.rs:43, 91-103 | present | | - |
| Nine groups with translated headings | EmojiPicker.svelte:17-28, 78-81 | emoji.rs:29-41, 104-117 | present | | - |
| Tooltip with the emoji's name on each | EmojiPicker.svelte:56 | emoji.rs:73-85 (none) | present | built with this inventory | |
| A pick is remembered among the last used | EmojiPicker.svelte:47-50 | emoji.rs:183-186 | present | | - |
| Picking one already given does nothing | Chat.svelte:899-903 | emoji.rs:167-182 | present | | - |
| Escape or a press outside closes | EmojiPicker.svelte:61; actions.ts:11-40 | dialogs.rs:1238-1240; ui.rs:3051-3052 | present | | - |

### Ephemeral.svelte (core/src/ephemeral.rs)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Row set apart (side bar, own ground), avatar, name | Ephemeral.svelte:37-45, 122-131 | chat.rs:2385-2407, 2512-2524 | present | | - |
| Avatar / name open the person's card | Ephemeral.svelte:39, 45 | none | absent | As for ordinary messages | M |
| Namesake tag (`people.sameName`) | Ephemeral.svelte:46-48 | none | absent | As for ordinary messages | S |
| "Ephemeral" tag with timer icon, tooltip `chat.eph.explain` | Ephemeral.svelte:49-51 | chat.rs:2408-2416 | present | | - |
| Countdown `m:ss` / `h:mm:ss`, ticking each second; gone when it ends | Ephemeral.svelte:15-21, 52; Chat.svelte:75-82 | chat.rs:2110-2118, 2201, 2416; ui.rs:2146 | present | | - |
| "Stop sending" on one's own while files go out (`chat.eph.stop`) | Ephemeral.svelte:54-56 | chat.rs:2419-2427, 2342-2361 | present | | - |
| "Remove now" (`chat.eph.dismiss`) | Ephemeral.svelte:57-59 | chat.rs:2428-2436, 2322-2340 | present | | - |
| Text with formatting, mentions | Ephemeral.svelte:61-63 | chat.rs:2438-2443 | present | Native also folds long ones | - |
| File tile: name, progress while arriving/sending, size when there, error | Ephemeral.svelte:75-84 | chat.rs:2446-2474 | present | Percent for the bar | - |
| File download once whole | Ephemeral.svelte:85-89 | chat.rs:2486-2495, 2365-2382 | present | Asks where to save | - |
| Spoiler cover on a file, click shows | Ephemeral.svelte:67, 92-94 | chat.rs:2182, 2475-2485 | present | | - |
| Arrived pictures shown inline, click opens the viewer | Ephemeral.svelte:25-34, 70-74, 117-119 | none (tile only) | in work | Inline pictures and viewer | - |
| Own status: `chat.eph.sending`, `chat.eph.sendingFiles`, `chat.eph.reachedNobody`, `chat.eph.reached` | Ephemeral.svelte:101-112 | chat.rs:2185-2198, 2508-2510 | present | | - |
| Failure line with warning icon | Ephemeral.svelte:99-100 | chat.rs:2500-2507 | present | | - |
| Reasons: stopped, sender gone, stalled, behind, access, nobody, damaged, too much | locales/en/chat.ts (chat.eph.*) | ui.rs:117-128, 1355, 1392-1396; chat.rs:2352 | present | | - |

### lib/copy.ts, lib/actions.ts, lib/util.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Copied selection formatted per message (`formatCopy`, `blocksText`, `selectedIn`) | copy.ts:15-92 | none | absent | See "Copying a selection" above | M |
| Popovers close on a press outside or Escape; a press on the opener is the opener's (`dismissable`) | actions.ts:11-40 | dialogs.rs:1238-1240; ui.rs:3042-3057 | present | | - |
| Field focused (and selected) when it appears (`autofocus`) | actions.ts:42-47 | emoji.rs:54-56 | present | | - |
| Clock times as the language writes them (`formatTime`) | util.ts:166, 172 | time.rs:20-36 | present | | - |
| Full date and time (`formatFull`) | util.ts:170, 313 | time.rs:81-83 | present | No seconds | - |
| Day labels (`formatDay`, `dayKey`) | util.ts:315-326 | time.rs:86-101 | partial | No weekday (row above) | S |
| Sizes: "1.5 KB", "2.3 MB", decimal mark of the language (`formatBytes`) | util.ts:185-189 | chat.rs:2605-2611 | partial | KB without a decimal; always a point, also in German | S |
| Spans: "2 h 5 min", "2 d 3 h" (`formatSpan`) | util.ts:175-183 | time.rs:104-119 | partial | "1 h 0 min"; days without hours, as "5 days" | S |
| Copy to the clipboard (`copyText`) | util.ts:343-365 | rich.rs:430 (`tx.copy`) | present | | - |
| Initials: first letter of the first and of the last word | util.ts:122-128 | parts.rs:559-570 (first two words) | partial | "Anna Maria Schmidt" is AM, not AS | S |
| Faces of signs for people without a picture, with a moving mouth while speaking (`faceOf`, `TALKING`) | util.ts:101-120 | theme.rs:756-780; parts.rs:501-520 | present | | - |
| Colour of a person from their key (`hueOf`) | util.ts:91-98 | theme.rs:746 | present | | - |
| Short key `abcd·efgh` (`shortId`) | util.ts:130 | ui.rs:2576-2578 (`cut_id`: eight characters, no dot) | partial | Cosmetic | S |
| Safe file names (`safeFileName`) | files.ts:97-104 | fetch.rs:432-450 | present | | - |
| Other helpers of util.ts (`cleanName`, `nameError`, `preparePicture`, `prepareCard`, `extractInviteCode`, `settle`, storage) | util.ts:51-88, 133-311, 335-341 | belong to settings, profile and invite dialogs | - | Outside this slice's views; not judged here | - |

## Inventory: sidebar, rail, connection states, voice, screens, soundboard

Electron = Svelte client (`client/src/...`), Native = `native/src/...` (and `core/src`). Verified in code, not in README/RELEASE.
Status: **present**, **partial**, **absent**, **in work** (another session builds it; current state described), **n/a** (only makes sense in a browser).
Size: S (< ~50 lines, certain), M, L. Paths are relative to the repository's root.

Things the task asked about that do **not exist in the Electron client either** (grep `ondrag|ondrop|draggable|contextmenu|PictureInPicture|window.open` over `client/src`): drag and drop of channels, of servers, of people between voice channels (no `voice_move` action in `client/src/lib/protocol.ts:256-257`, only `voice_mute`/`voice_kick`); a context menu on a channel or on a server icon; pop-out and picture-in-picture of a screen; soundboard search and favourites; collapsing the Text/Voice sections (only the DM lists and the banner fold); a noise-suppression toggle in the sidebar (it is in the settings). The only drop target is files onto the chat (`Chat.svelte:1018`), the only context menu is the person menu (`lib/people.svelte.ts:168-179`).

### Sidebar.svelte: header and server menu

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Server name as a button, chevron on hover, opens menu under it | components/Sidebar.svelte:206-216 | ui/sidebar.rs:44-102 | present | | |
| Menu closes on Escape / press elsewhere | Sidebar.svelte:218 (`dismissable`) | ui.rs:3043, ui/dialogs.rs:961-967 | present | | |
| Menu: Invite people (`canInvite`) | Sidebar.svelte:219-228 | sidebar.rs:764-770; ui.rs:316-321 | present | native `can_invite` has no fallback for a server without `mod` (web: admins only there, `server.svelte.ts:701-705`) | S |
| Menu: Files (some channel with `manage_messages`, feature `files`) | Sidebar.svelte:229-238 | sidebar.rs:754-780 | present | | |
| Menu: Groups and access (admin, feature `acl`) | Sidebar.svelte:239-248 | sidebar.rs:781-791 | present | | |
| Menu: Notifications (feature `read`) | Sidebar.svelte:249-258 | sidebar.rs:792-805 | present | | |
| Menu: Moderation (mod and up, feature `mod`) | Sidebar.svelte:259-268 | sidebar.rs:806-820 | present | | |
| Menu: New text channel / New voice channel (admin) | Sidebar.svelte:269-286 | sidebar.rs:821-842 | present | | |
| Menu: Server settings (owner only) | Sidebar.svelte:287-296 | sidebar.rs:843-857 | present | | |
| Menu: Copy address (clipboard) | Sidebar.svelte:297-299 | sidebar.rs:858-868 (`tx.copy`) | present | | |
| Menu: Leave server (confirm; `act`, not owner) | Sidebar.svelte:99-110, 300-304 | sidebar.rs:870-886 | present | | |
| Menu: Remove from list (confirm) | Sidebar.svelte:112-114, 305-307 | sidebar.rs:887-901; dialogs.rs:525 | present | | |
| Title "Schatter" when there is no server | Sidebar.svelte:311 | sidebar.rs:25-31 (no header) | partial | native shows no title at all | S |
| Header in the DM view: title + "New direct message" plus | Sidebar.svelte:192-204 | none | in work | DMs/inbox session; native lists DMs inside each server (sidebar.rs:169-238) | |
| Server picture (banner) above the channels, click folds/unfolds, tooltip show/hide, kept in settings | Sidebar.svelte:315-335 | sidebar.rs:105-136 | present | native: fixed 120 px height instead of the picture's own shape | |

### Sidebar.svelte: direct messages

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| DM list per server, server label when several | Sidebar.svelte:338-349 | sidebar.rs:169-238 (per server, in the channel list) | in work | separate DM view, server labels | |
| Fold the DM list / the archive (count or dot on the folded head) | Sidebar.svelte:122-148 | none | in work | | |
| DM row: avatar, name, mention count or unread dot; hover/right-click person card | Sidebar.svelte:150-171 | sidebar.rs:216-237 | in work | native shows a count "1" for unread (sidebar.rs:233) and no card/menu | |
| Archive / unarchive a conversation (feature `archive`) | Sidebar.svelte:172-182 | none (grep `archive` in native/src: nothing) | in work | | |
| Empty hint "No direct messages yet" | Sidebar.svelte:348 | none | in work | | |

### Sidebar.svelte: text channels

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Section head "Text" + plus (admin) | Sidebar.svelte:351-363 | sidebar.rs:240-255, 916-923 | present | | |
| Row: `#` or lock (restricted), name, opens channel | Sidebar.svelte:365-373 | sidebar.rs:256-266, 359-376 | present | | |
| Mention count badge, else unread dot | Sidebar.svelte:374-378 | sidebar.rs:299-303 | present | | |
| Files button on hover (`manage_messages`) | Sidebar.svelte:380-389 | sidebar.rs:269-281 | present | | |
| Channel settings button on hover (admin + `acl`) | Sidebar.svelte:390-399 | sidebar.rs:282-294 | present | | |
| Delete button on hover (admin) with confirm | Sidebar.svelte:81-97, 400-404 | sidebar.rs:295-297, 378-408 | present | built with this inventory | |

### Sidebar.svelte: voice channels and who is in them

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Section head "Voice" + plus (admin) | Sidebar.svelte:409-421 | sidebar.rs:307-322 | present | | |
| Join: double click with a mouse, single tap/pen/key; single click opens the channel's text | Sidebar.svelte:71-74, 425-437 | sidebar.rs:344-346; ui.rs:2245-2263 | partial | native joins on a single click, and a click on the channel one is in **leaves** the call (web does nothing there, `voice.svelte.ts:409`). Tooltip `sidebar.channel.joinHint` missing. Tied to voice-channel text (in work) | S once voice text exists |
| Row lit while in that call (`aria-pressed`) | Sidebar.svelte:423-428 | sidebar.rs:324-340 | present | | |
| Button to the voice channel's text, with mention count / unread dot | Sidebar.svelte:438-459 | none | in work | voice-channel text chat | |
| Channel settings button on a voice channel (admin + `acl`) | Sidebar.svelte:460-469 | none: only delete (sidebar.rs:347-352); the dialog itself knows voice channels (dialogs.rs:2092-2097) | present | built with this inventory | |
| Delete voice channel with confirm | Sidebar.svelte:470-474, 88-92 | sidebar.rs:347-352, 394-398 | present | body for a voice channel with text (`deleteVoiceTextBody`) belongs to voice text (in work) | |
| Occupants listed by name under the channel | Sidebar.svelte:476-477; server.svelte.ts:778 | sidebar.rs:426-427 | present | | |
| Avatar with speaking ring (only in the call one is in) | Sidebar.svelte:485-495 | sidebar.rs:432, 443-453 | present | | |
| State icon + tooltip: muted by moderator / may not speak here / deafened / muted | Sidebar.svelte:36-37, 497-503 | sidebar.rs:462-487 | present | | |
| Click an occupant: person card (profile, message, poke, volume when in the same call, moderation) | Sidebar.svelte:487 (`use:person`); PersonCard.svelte:460-470 | sidebar.rs:513-531: volume popover only, and only when in the same call and not oneself | partial | no card from an occupant (nothing happens for people in another channel or for oneself) | S |
| Hover an occupant: card after a rest; right click / menu key: person menu | lib/people.svelte.ts:152-173 | none | absent | | S (right click, see list) |
| Per-person volume 0-200 % (slider, saved per user) | PersonCard.svelte:460-470; voice.svelte.ts:455-488 | dialogs.rs:1001-1043 (−/+ 5 % steps); net.rs:2151-2167; store.rs:123 | present | steps instead of a slider | |
| Per-person local mute | none (volume 0 only) | none (volume 0 only) | present | same on both | |
| Moderator: mute in voice / disconnect from voice | PersonCard.svelte:669-672 | ui/members.rs:529-551 (card in the member list) | present | reachable from the member list only, not from the occupant row | |
| Watch / stop watching a screen (button on the occupant, only in the same call) | Sidebar.svelte:505-524; voice.svelte.ts:623-638 | sidebar.rs:488-500; ui.rs:2330-2366 | partial | no pressed look while watching (web: accent, `.screen.watching`); short tooltips `watchShort`/`stopWatchingShort` not used | S |
| "Sharing a screen" mark where one cannot watch (not in the call, or oneself) | Sidebar.svelte:525-529 | sidebar.rs:501-511 (adds the number of viewers) | present | | |
| At most N screens watched | no limit (64 streams, voice.svelte.ts:1926) | 6, with notice `native.watch.most` (ui.rs:524, 2355-2364) | present | native limit is its own | |

### Sidebar.svelte: voice panel

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Status line: Sharing your screen / May not speak here / Muted by a moderator / Voice connected / Connecting / Reconnecting | Sidebar.svelte:42-56, 552 | sidebar.rs:543-571 | present | | |
| Status "Voice unavailable" + error text + Dismiss (x) while failed | Sidebar.svelte:553-554, 641-649; voice.svelte.ts:1113-1122, 1182-1183, 1223-1224 | none: a failed call is forgotten and a notice is said (net.rs:3118-3122, 3820-3842) | partial | no lasting failed panel; the reason is a 6 s notice in the chat footer only | M |
| Second line: channel name, " · server" when it is another server | Sidebar.svelte:561-565 | sidebar.rs:573-588, 675 | present | | |
| Second line: passing notice (6 s) | Sidebar.svelte:58-63, 555-556 | ui.rs:1142-1146, 2175-2182; drawn in ui/chat.rs:1692-1699 | partial | notices are drawn only under an open channel; with no channel open (connection states) they are not shown at all | S |
| Second line: what the share sends (`1080p · 60 fps · 7.8 Mbit/s`), tooltip with detail | Sidebar.svelte:557-560; voice.svelte.ts:164-175, 1569-1611 | sidebar.rs:677-682; ui.rs:3062-3091; net.rs:3944-3975 | partial | detail always says "H.264 … encoded by the processor" (ui.rs:3077-3083); `detailGpu` belongs to VA-API (in work) | S after VA-API |
| Mute / Unmute button | Sidebar.svelte:570-583; voice.svelte.ts:427-438 | sidebar.rs:596-604; ui.rs:2376-2384 | present | | |
| Mute button disabled, mic-off icon and label of the reason while silenced | Sidebar.svelte:569-582 | sidebar.rs:596-603 | partial | label is right, but the button still switches and shows the open microphone | S |
| Microphone not sent while silenced | voice.svelte.ts:920-933 | net.rs:3311-3322 (no such check; the server drops it) | partial | harmless, costs upload | S |
| Deafen / Undeafen button | Sidebar.svelte:584-594; voice.svelte.ts:440-453 | sidebar.rs:605-622; ui.rs:2386-2389 | present | built with this inventory: deafening mutes, hearing again gives back what was, unmuting while deafened undeafens | |
| Soundboard button (feature `sound`), lit while open | Sidebar.svelte:595-609 | sidebar.rs:591, 623-629 | partial | not lit in the accent while a sound plays (`class:sharing={!!voice.playing}`) | M (window is not told what plays) |
| Share button: starts a share / stops it; lit while sharing | Sidebar.svelte:610-639 | sidebar.rs:630-657; ui.rs:2042-2060 | present | | |
| Share button disabled with "You may not share your screen here" (no `share` permission or silenced), and while not connected | Sidebar.svelte:611, 618-631; voice.svelte.ts:400-402 | sidebar.rs:632-656 (always active; the server's refusal comes as a notice, net.rs:1715-1721) | partial | no permission check, no `sidebar.voice.noShare` | S |
| Share button hidden where capture does not exist | Sidebar.svelte:610; voice.svelte.ts:386-388 | always shown | in work | Windows capture | |
| Share menu "What do you share?": Text and code / A game or video (asked every time, remembered) | Sidebar.svelte:29-34, 651-659; voice.svelte.ts:499-506 | dialogs.rs:1095-1115 (right click on Share; left click starts with what is kept) | present | other flow: not asked at each start | |
| Share menu: which programs' sound (ShareSound) | Sidebar.svelte:660 | dialogs.rs:1116-1165, 1198 | present | see ShareSound below | |
| Picking the screen/window | Electron picker `desktop/main.js:524-538` | dialogs.rs:1047-1094 (screen, monitors, windows, portal); ui.rs:2027-2037 | present | Windows: in work | |
| Show the mouse pointer in the share | browser's default | dialogs.rs:1173-1184 | present | native extra | |
| Own share preview in the panel | Sidebar.svelte:663-665 | sidebar.rs:685; ui/screens.rs:237-254 | partial | see SharePreview below | |
| Leave voice (hang up) | Sidebar.svelte:641-649; voice.svelte.ts:416-425 | sidebar.rs:658-662; net.rs:2066-2070 | present | | |
| Error note that stays after voice ended (kicked, moved, refused…), click dismisses | Sidebar.svelte:667-671; voice.svelte.ts:1016-1017, 1043 | notice for 6 s (net.rs:3824-3842; ui.rs:1888-1890) | partial | goes away by itself; invisible without an open channel | S (with the notice row above) |
| Missing microphone / speakers said in the panel | error text (voice.svelte.ts:237-254) | sidebar.rs:686-691 | present | | |
| Me bar: avatar (speaking ring), name, gear on hover, opens settings | Sidebar.svelte:673-684 | sidebar.rs:696-743 | present | | |
| Collection button with count of cases waiting | Sidebar.svelte:685-700 | none | in work | cases/collection | |

### ServerRail.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Direct messages button with mention count / unread dot, rule under it | ServerRail.svelte:9-25 | none | in work | inbox and DMs | |
| A button per server: picture or initials, tooltip name, opens it | ServerRail.svelte:26-41 | ui/rail.rs:31-80, 103 | present | | |
| Server in view: rounded square in the accent | ServerRail.svelte:29, 86-88 | rail.rs:47-59, 81-87 | present | | |
| Dimmed while not ready | ServerRail.svelte:30 | rail.rs:60-62 | present | | |
| Mention count badge, else unread dot (not for the server in view) | ServerRail.svelte:42-46 | rail.rs:88-100 | present | | |
| Add a server (plus) | ServerRail.svelte:49-57 | rail.rs:112-125 | present | | |
| Right click a server: its menu | none | rail.rs:104-109 | present | native extra | |
| Next server by key | none | ui.rs:2822, 2399-2405 (Ctrl+PageDown) | present | native extra | |

### ConnState.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Open-navigation button (narrow screens) | ConnState.svelte:23-25 | none | n/a | | |
| Watched screens stay above the state | ConnState.svelte:28 | ui.rs:2947-2951 | present | | |
| No server: "Add a server to begin." + button | ConnState.svelte:31-33 | dialogs.rs:2954-2963 | present | | |
| Invite only: text (or the server's error), field, Join (disabled while empty) | ConnState.svelte:34-47 | dialogs.rs:2996-3025, 483-497 | present | native also takes a claim code | |
| Error: message + Try again | ConnState.svelte:48-54 | dialogs.rs:3026-3042, 3060-3073 | present | | |
| Identity changed: "Trust the new identity" | ConnState.svelte:50-51 | dialogs.rs:3043-3059; net.rs:1836-1844 | present | native shows Try again beside it | |
| Offline: "{name} cannot be reached. Trying again (attempt {tries} of {limit})." + Try now | ConnState.svelte:55-57 | dialogs.rs:2974-2994; sidebar.rs:151-160 | present | built with this inventory: `native.conn.offline`, without a count, since native does not stop trying (see "Give up after 8 failures") | |
| Ready without channels: "No text channels here yet." | ConnState.svelte:58-59 | dialogs.rs:2967-2969 | present | | |
| Connecting: breathing mark + "Connecting to {name}" | ConnState.svelte:60-63 | dialogs.rs:2970-2973 | partial | no moving mark | S |
| "Remove from list" under every state that is not ready | ConnState.svelte:65-69 | none here (only in the server menu, sidebar.rs:887-901) | absent | | S |
| Reconnecting note above the channels | none (state page) | sidebar.rs:151-160 | present | native extra (same placeholder fault) | |

### Welcome.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Mark and "Schatter" heading | Welcome.svelte:19-20 | ui.rs:2895-2904 (the question as heading) | partial | no mark, no product name | S |
| Name field, focused, length limit | Welcome.svelte:21-32 | ui.rs:2906-2921 (cap 32); ui.rs:990-992 | present | | |
| What a server would refuse is said (`core.name.empty/long/invisible`), Continue disabled | Welcome.svelte:9, 33-34; lib/util.ts:147-164 | ui.rs:2886-2894 (only "not empty") | partial | no check for invisible/control characters, no message, button not disabled | M (port `nameProblem`) |
| Continue / Enter | Welcome.svelte:11-14, 34 | ui.rs:2917, 2922-2930 | present | | |
| Hint "No account, no email…" | Welcome.svelte:35 | ui.rs:2905 | present | | |

### VoiceStage.svelte (people of a voice channel on its text page)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Fire in letters: embers / low / high while someone speaks; still with less motion | VoiceStage.svelte:21-35, 63-74, 125 | none (grep `voice.people`, `stage-fire`: nothing) | in work | whole component, with voice-channel text | L |
| Seats around the fire, "+N" when out of room | VoiceStage.svelte:76-94, 127-147 | none | in work | | |
| Each person: avatar, speaking, state icon, opens their card | VoiceStage.svelte:100-119 | none | in work | | |
| Shared screens as a "TV" with viewers seated before it; "Watch screen" button; own capture live in it | VoiceStage.svelte:39-62, 150-181 | none | in work | | |
| "Nobody is in {name}." and "Join voice" button | VoiceStage.svelte:183-194 | none | in work | | |
| Stage hidden while a screen is watched | VoiceStage.svelte:96-97, 121 | none | in work | | |

### ScreenStage.svelte, ScreenTile.svelte, Viewers.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Watched screens above the messages, one large or a grid | ScreenStage.svelte:13-29, 42-44 | ui/screens.rs:19-50; ui/chat.rs:1481, 1500 | present | | |
| "Waiting for the screen" until pictures come | ScreenTile.svelte:81-83 | screens.rs:71-77 | present | | |
| Name of whose screen it is | ScreenTile.svelte:86 | screens.rs:146-149 | present | | |
| Viewer count (eye) top right, names on hover/focus | Viewers.svelte:9-29 | screens.rs:56-70, 151-160 | present | names as a tooltip | |
| Screen sound volume 0-200 % (slider, step 5), percent shown, saved per user | ScreenTile.svelte:88-104; voice.svelte.ts:640-681 | screens.rs:165-234 (−/+ 10 %); net.rs:2131-2150 | present | steps instead of a slider | |
| Mute / unmute a screen's sound (not kept) | ScreenTile.svelte:105-114 | screens.rs:176-199 | present | icon does not turn to speaker-off while deafened | S |
| Sound controls only where the screen has sound | ScreenTile.svelte:24, 88 | screens.rs:79-82; ui.rs:1275-1283 | present | | |
| Deafen silences screen sound too | voice.svelte.ts:652-653 | net.rs:3251, 3268; crates/audio/src/mixer.rs:397-401 | present | | |
| Full screen for one tile (button, double click), leave full screen | ScreenTile.svelte:57-60, 80, 127-135 | screens.rs:113-126, 141-144; ui.rs:2301-2308 | present | | |
| All watched screens in full screen together | ScreenStage.svelte:10, 26; ScreenTile.svelte:116-126 | screens.rs:95-112 (the tiles button switches one/all while full) | partial | no single button that puts all on the full screen from the window; in the window the button enlarges one tile instead (label `voice.preview.open`) | S |
| Escape leaves full screen | browser | ui.rs:3046-3049 | present | | |
| Stop watching (x) | ScreenTile.svelte:136-144 | screens.rs:127-132 | present | | |
| Controls fade when the pointer rests 2.5 s | ScreenTile.svelte:47-55, 75-77 | none (always drawn) | absent | | M |
| A watched screen closes when its share ends or its owner leaves | voice.svelte.ts:1073-1074 | ui.rs:1464-1478, 2007 | present | | |
| Watched screens asked again after voice reconnects | voice.svelte.ts:956-959, 1091, 1214-1215 | ui.rs:1238-1244 | present | | |
| Pop-out / picture-in-picture | none | none | present | neither has it | |
| Watch / stop watching by key | none | ui.rs:2848 (Ctrl+Shift+W) | present | native extra | |

### SharePreview.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Small picture of one's own share in the voice panel (still, renewed every 30 s) | SharePreview.svelte:14-46, 64 | screens.rs:237-254 (live) | present | | |
| Click: the share large and live in a dialog ("Your shared screen") | SharePreview.svelte:56-65, 71-76 | none (tooltip only, screens.rs:248) | absent | | M |
| Who watches one's own share (count, names on hover) | SharePreview.svelte:66-68 | only as a tooltip on one's own occupant row: "Sharing a screen · n" (sidebar.rs:502-510), no names | partial | no count on the preview, no names | S |

### ShareSound.svelte (which programs a share carries the sound of)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Shown only where programs can be told apart (Linux/PipeWire) | ShareSound.svelte:6-27, 42 | dialogs.rs:1116-1122; ui.rs:2094-2103; share_sound.rs | present | | |
| List renewed while open (2 s) | ShareSound.svelte:21-22 | ui.rs:2134-2139 (1 s) | present | | |
| "Every program" checkbox | ShareSound.svelte:47-55 | dialogs.rs:1124-1139 | present | | |
| A checkbox per program, "name · title"; picked ones stay listed as "not playing now" | ShareSound.svelte:31-34, 56-66 | dialogs.rs:1140-1163 | present | | |
| "Nothing is playing right now…" | ShareSound.svelte:67-69 | dialogs.rs:1148-1150 | present | | |
| Explanation behind the label (`voice.sound.tip`) | ShareSound.svelte:44-46 | dialogs.rs:1198 (label only) | partial | tip not shown | S |
| A running share follows the pick at once | voice.svelte.ts:695-700 | ui.rs:2107-2116, 1091-1103; net.rs:3534-3538 | present | | |
| Share with or without sound at all | browser picker | dialogs.rs:1185-1197 (`native.share.sound`) | present | | |

### Soundboard.svelte and lib/sounds.svelte.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Panel beside the voice controls; title; close (x) | Soundboard.svelte:128-154 | ui/soundboard.rs:207-248 (in the column above the panel) | present | | |
| Closes on a press elsewhere, on Escape, and when a dialog opens | Soundboard.svelte:46-49, 133 | none (only the x and the button) | partial | Escape closes it now (built with this inventory); an opening dialog still leaves it open | |
| Soundboard volume 0-100 % (slider), applies to a sound that plays | Soundboard.svelte:137-147; voice.svelte.ts:903-907 | soundboard.rs:95-114, 251 (−/+ 10 %, not below 10 %) | partial | not below 10 %; a playing sound keeps its volume | S (floor) / M (live) |
| Edit / Done mode | Soundboard.svelte:148-150 | soundboard.rs:226-241 | present | | |
| Hint when it cannot play: join first / silenced / no mixer | Soundboard.svelte:155-163 | notice on press only when not connected (net.rs:2481-2484) | partial | no hint in the board; nothing said while silenced (`people.sound.silenced`) | S |
| Pads disabled while it cannot play | Soundboard.svelte:179, 227 | none | partial | pads look playable | S (with the hint) |
| Problems said in the board (`role="alert"`) | Soundboard.svelte:164 | as notices (soundboard.rs:486, 524-528) | present | | |
| "Mine" with "n of m" places for the role | Soundboard.svelte:168; server.svelte.ts:3161-3164 | soundboard.rs:31-43, 252-265 | present | | |
| Own pad: colour, name, plays; dimmed and "fewer places" tooltip beyond the role's places | Soundboard.svelte:170-185 | soundboard.rs:66-93, 117-148 | partial | tooltip `people.sound.fewerSlots` missing (dimmed only) | S |
| Pad lit while its sound plays | Soundboard.svelte:174, 178, 222, 226 | none | absent | the window is not told what plays | M |
| Press a playing pad again: stops; another pad: replaces | voice.svelte.ts:809-812 | net.rs:2485-2494, 3402-3409 | present | | |
| Add an own sound (file picker, audio only, 5 MB, name from the file, next colour) | Soundboard.svelte:72-77, 186-190, 212; sounds.svelte.ts:51-62 | soundboard.rs:469-490; store.rs:638-662 | partial | a file that is no sound is now said to be none (built with this inventory); "too many" is said in English; the add button stays when all places are taken | |
| Hint "kept on this device" / "your role has no places" | Soundboard.svelte:192-196 | soundboard.rs:266-278 | present | | |
| Edit own: name (32), colour, delete | Soundboard.svelte:197-211 | soundboard.rs:189-192, 315-341, 393-467 | partial | eight fixed colours instead of any colour | M |
| Own sounds kept locally (IndexedDB / files), storage errors said | sounds.svelte.ts:17-86 | store.rs:613-685 | present | | |
| Server sounds listed, play (fetched from `/api/file/<hash>`) | Soundboard.svelte:66-70, 215-233 | soundboard.rs:149-188; net.rs:2500-2518 | present | | |
| "No sounds for your role" | Soundboard.svelte:240-242 | soundboard.rs:150-152 | present | | |
| Add a server sound (admin): size limit said, name cleaned to the server's limit, `sound_add` | Soundboard.svelte:89-108, 234-238 | soundboard.rs:282-294, 492-532 | present | name cut to 32 chars, not checked against the server's rule | |
| Edit a server sound (admin): name, colour, who may play (everyone / mods / admins), delete: `sound_update`, `sound_delete` | Soundboard.svelte:110-125, 243-273 | soundboard.rs:193-203, 342-367, 380-387, 445-466 | present | fixed colours; a name the server refuses is not said before sending | |
| Server pads not editable without admin | Soundboard.svelte:227, 244 | soundboard.rs:160-176 | present | | |
| Sound mixed into what is sent, heard by oneself, microphone gate shut meanwhile | voice.svelte.ts:825-842, 866-879, 920-933 | net.rs:3209-3229, 3395-3411, 3311-3322 | present | | |
| Decoded sounds kept for the next press, bounded | voice.svelte.ts:849-864 (64 MB) | net.rs:272, 3876-3879 (16 sounds, 30 s each: sounds.rs:22) | present | | |
| "This sound could not be played." | voice.svelte.ts:843-846 | net.rs:3884-3886 | present | | |
| A sound stops when one is silenced or leaves | voice.svelte.ts:1054-1055, 1272-1273 | net.rs:3559-3568 (leaving); none for silenced | partial | plays on into nothing while silenced | S |
| Search, favourites | none | none | present | neither has it | |

### lib/voice.svelte.ts: the call

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| One call across all servers; joining another leaves the first | voice.svelte.ts:256-260, 408-414 | net.rs:2060-2065; ui.rs:2254-2262 | present | | |
| `voice_join` with an offer, answer/offer exchange (`voice_sdp`) | voice.svelte.ts:1151-1170, 947-980 | net.rs:3062-3100; core/src/voice.rs | present | | |
| `voice_leave` | voice.svelte.ts:1241 | net.rs:3285-3287 | present | | |
| `voice_state` {muted, deafened} | voice.svelte.ts:1692-1695 | net.rs:3267-3278 | present | | |
| Join muted (setting) | voice.svelte.ts:412 | ui.rs:2265-2272 | present | | |
| Push to talk: key down/up in the window, released when the window loses focus | voice.svelte.ts:367-374, 1697-1703 | ui.rs:2805-2807, 2868-2882, 2392-2397, 2783-2785 | present | | |
| Voice gate: always / when I speak / push to talk, threshold and hold | voice.svelte.ts:920-933, 1729-1770 | net.rs:3144-3203; crates/gate | present | settings page: other slice; native adds Ctrl+G | |
| Microphone level, gate open, test and monitoring | voice.svelte.ts:265-280, 768-797, 909-913 | net.rs:3326-3384, 3988-4006 | present | | |
| Echo cancellation / noise suppression / automatic gain (browser constraints) | voice.svelte.ts:1187-1194 | echo only (net.rs:3249; crates/audio/src/echo.rs:34 turns noise suppression off) | partial | no noise suppression or automatic gain as options (the gate's RNNoise detects voice only) | settings slice |
| Chosen microphone, falls back to the default when it is gone | voice.svelte.ts:1195-1206 | net.rs:2168-2175, 3295-3307; crates/audio/src/devices.rs | present | | |
| "The microphone went away…" | voice.svelte.ts:758-766 | net.rs:4048-4073 (`native.device.*`) | present | | |
| Media errors in words (denied / no device / in use / other) | voice.svelte.ts:237-254 | net.rs:3120, 3245, 3366, 3372: `"Voice: …"` in English only | partial | not translated; use `voice.media.other`, `voice.media.noDevice` | S |
| Speaking: oneself by the gate, others by level; a muted person never shown speaking | voice.svelte.ts:1827-1863 | net.rs:4007-4042; sidebar.rs:432, 703 | present | | |
| Tone: joined / someone joined | voice.svelte.ts:1060-1063, 1308-1311 | ui.rs:1245-1259, 1997-1999; net.rs:296 | present | | |
| Tone: left / someone left / ended on purpose | voice.svelte.ts:424, 1018, 1064-1068 | ui.rs:1263-1265, 2000-2002; net.rs:297 | present | | |
| Tone: someone starts sharing | voice.svelte.ts:1069-1072 | ui.rs:1994-1996; net.rs:298 | present | | |
| Tone: poke (knocks twice) | voice.svelte.ts:1884-1885; app.svelte.ts:512 | ui.rs:1908; net.rs:287-294 | present | | |
| Tones: mute (480→320 Hz), unmute (320→480), deafen (400→220), undeafen (220→400) | voice.svelte.ts:433, 449, 1895-1898 | none: `Tone` is Join/Leave/Stream/Poke (net.rs:276-282) | present | built with this inventory | |
| Tones switch and their own volume | voice.svelte.ts:1871, 1901 | ui.rs:2010-2023 | present | | |
| Window asks for attention when someone joins/leaves/shares (setting) | voice.svelte.ts:363, 1062-1071; app.svelte.ts:188, 385-392 | none (grep flash/attention/urgent) | absent | | M |
| Reasons voice ended on purpose (moved, channel deleted, kicked, timed out, no access) | voice.svelte.ts:50-59, 1010-1020 | net.rs:3824-3830 | present | as a 6 s notice | |
| Faults in words (lost, setup, afresh, server, ended, connect failed) | voice.svelte.ts:65-71, 1021, 1172-1175 | net.rs:3831-3838 | present | | |
| Rejoins by itself after a fault | voice.svelte.ts:1209-1232 (once) | net.rs:3801-3819, 668 (up to 5, waiting longer each time) | present | | |
| Server connection lost: "Reconnecting", rejoined when it is back | voice.svelte.ts:1077-1106 | net.rs:1807-1814, 3429-3435; sidebar.rs:564-568 | present | | |
| Server connection gave up (banned, removed): "Voice ended: {server} is no longer connected." | voice.svelte.ts:1082-1090 | net.rs:1599-1601 (voice forgotten, nothing said) | partial | no `voice.closed.gaveUp` notice | S |
| Server removed from the list: call ends | voice.svelte.ts:1109-1111 | net.rs:1854-1860 | present | | |
| Join or share refused: the server's words shown | voice.svelte.ts:1029-1044 | net.rs:1699-1721; ui.rs:1888-1890 | present | | |
| 20 s without media: "Voice could not connect, though text does…" | voice.svelte.ts:1172-1175 | net.rs:3831 (`timeout` from the core) | present | | |
| Not supported / needs HTTPS | voice.svelte.ts:1114-1121 | none | n/a | | |

### lib/voice.svelte.ts and lib/floor.ts: sharing a screen

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| `screen_start` {audio} / `screen_stop` | voice.svelte.ts:534, 575 | net.rs:2093-2128, 3595-3600 | present | | |
| `screen_watch` {user, watch} | voice.svelte.ts:637 | net.rs:2279; core | present | | |
| Quality from the settings (size, pictures a second, Mbit/s within the server's limit), applied to a running share | voice.svelte.ts:491-493, 703-712, 1389-1397, 1644-1676 | ui.rs:2063-2089, 1091-1103; net.rs:3507-3557 | present | settings page: other slice | |
| Text (sharp) or game (smooth) | voice.svelte.ts:521, 1649, 1672 | ui.rs:2065, 2078-2085; rate.rs | present | | |
| Share for games held at two thirds of its size and 30 pictures when the connection is short, let go later | lib/floor.ts:13-99; voice.svelte.ts:1612-1628, 1663-1671 | rate.rs:7-9, 33-44, 65 | present | | |
| Codec: H.264 when the graphics card encodes, else VP8 | voice.svelte.ts:1459-1478 | H.264 always (net.rs:3086, 3916) | in work | VA-API encoder | |
| Share started again in a codec a viewer can show (`screen_codecs`) | voice.svelte.ts:986-1002, 1513-1566 | none (only declared in core/src/wire.rs:1343) | absent | a viewer that cannot show native's H.264 gets no picture and nothing is said | M |
| Sound of the screen: system/window sound in the browser, a virtual device on Linux, stereo at 128 kbit/s | voice.svelte.ts:72, 1399-1456, 1680-1689 | share_sound.rs; net.rs:4311-4317; crates/audio/src/loopback.rs | present | Windows: in work | |
| "Shared without sound: this system cannot keep the call out of it." | voice.svelte.ts:1420-1428 | none | n/a | Electron on Windows only | |
| "The screen could not be shared." | voice.svelte.ts:535-536 | net.rs:3755-3757, 3938-3940 (English, with the reason) | partial | not translated; `voice.share.failed` exists | S |
| What was chosen is gone: say so, share nothing in its place | browser ends the track (voice.svelte.ts:525-527) | ui.rs:2047-2051 (`native.share.gone`) | present | | |
| The server ends our share: capture stops | voice.svelte.ts:1050-1053 | net.rs:3749-3761 | present | | |
| Share kept through an automatic rejoin | voice.svelte.ts:583-620 | net.rs:3481-3491, 3571-3578 | present | | |
| Start / stop sharing by key | none | ui.rs:2847 (Ctrl+Shift+S) | present | native extra | |
| Stop someone else's share (moderator) | none | none | present | neither has it; `voice_kick` only | |
| Join / leave, next voice channel, mute, deafen by key in the window | none in the window (global keys are the desktop shell's, app.svelte.ts:355-359) | ui.rs:2824-2827 (Ctrl+J, Ctrl+Shift+J, Ctrl+M, Ctrl+D) | present | native extra | |

## Inventory: people, inbox/DMs, file browser, games, cases — Svelte client vs native client

Verified in code on branch `claude/native-inventory` (HEAD 6658e51). Nothing was built or run.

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
| `n/ui` | native/src/ui.rs |
| `n/net` | native/src/net.rs |
| `n/play` | native/src/play.rs |

Status words: **present**, **partial**, **absent**, **in work** (another session is building it; the current state is still described, with "absent"/"partial" in brackets). Size: S (< ~50 lines, certain), M, L.

Things the brief asked about that the Svelte client itself does **not** have (so there is no row): a note on a person, key verification / fingerprint comparison (`lib/verify.ts` is only the Ed25519 check used for messages, pokes and games), nickname, "move to voice channel", copy name, member search or filter in the members list, per-person message statistics, archive inside `Inbox.svelte`/`NewDm.svelte` (archive is in Sidebar.svelte: `sidebar.dm.archive`, `srv:3422 setArchived` → `dm_archive`), file preview / grid view / multi-select / drag-to-move in the file browser.

### Members.svelte (members list)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| List of everyone on the server, in the right-hand pane | Mem:94-108, App.svelte:107 | n/mem:63-219 | present | Native draws at most 500 per group (`MAX_SHOWN`, n/mem:17); web draws all | - |
| Sorting: role rank desc, then name, then key | Mem:21-25 | n/mem:22-30 | present | Native compares lower-cased chars, web uses `localeCompare` (locale collation) | - |
| Group "Online" with heading | Mem:31, 95 (`people.group.online`) | n/mem:94-112 | present | - | - |
| Group "Offline" with heading | Mem:32, 96 (`people.group.offline`) | n/mem:94-112 | present | - | - |
| Group "Guests — N": members below `regular` on a server that has that role, folded at the bottom, online guests first | Mem:29-34, 97-107 (`people.group.guests`) | none (grep `guests`, `Regular` in n/mem: only `role_label`) | in work (absent) | Guests are mixed into Online/Offline. Needs `has_regular`, a third section pinned to the bottom, online-first order | M |
| Guests fold: collapsed by default, chevron, state kept (`localStorage schatter.guestsOpen`), `aria-expanded` | Mem:35-51, 99-105 | none | in work (absent) | No fold, nothing persisted (would be a `Prefs` field in native/src/store.rs) | M (with the row above) |
| Row: avatar 28 px, dimmed when offline | Mem:75 | n/mem:169-179 | present | - | - |
| Row: name, truncated; dimmer when offline; lit on hover/open | Mem:76, 172-180 | n/mem:148-187 | present | - | - |
| Row: name tag (start of key, mono) when someone else bears the same name; tooltip `people.sameName` | Mem:77-79; srv:822-838; protocol.ts:656 `sharedNames` | none (grep `sameName`, `name_tag`: nothing) | absent | Needs a `shared_names` set over `state.members` + former names, then `text(short)` + `.help(t("people.sameName"))` in the row | M |
| Row: group colour swatches, tooltip = group name | Mem:80-82 | n/mem:117-123, 189 | partial | Swatches shown (max 4), but no tooltip with the group name | S: `parts::swatch(..).help(cut(&g.name,32))` at n/mem:189 (carry the name in the `swatches` vec built at n/mem:117) |
| Row: "timed out" instead of role while a timeout runs | Mem:53, 83-84 (`people.timedOut`) | n/mem:116, 140-141 | present | - | - |
| Row: role word only for roles above `regular` (moderator, admin, owner) | Mem:85-86 | n/mem:142-143 | in work (partial) | Native shows a label for every role except `Member`, so a `Regular` gets the word "member" on every row | S: n/mem:142 `m.role != Role::Member` → `m.role > Role::Regular` |
| Speaking ring on the row's avatar | not in Mem (Avatar gets no `speaking` there) | n/mem:115, 176 | present (native extra) | - | - |
| Hover (400 ms rest) opens the person card, unpinned; leaves 240 ms after the pointer | Mem:73; ppl:47-81, 152-157 | none | absent | Native has no hover card anywhere; card opens on press only | M |
| Click opens the card pinned; click again closes | Mem:73; ppl:89-98 | n/mem:193-214 | present | Opens inline under the row (`menu_here`), not floating beside it | - |
| Right click / menu key / long press opens the person menu at the pointer | ppl:168-173 | none (`on_secondary_press` only in rail.rs:104, sidebar.rs:648) | absent | Native has one merged card+menu, opened by left click only | S: add `.on_secondary_press` on the row at n/mem:193 doing the same as `on_press` (the merged card already holds every menu entry) |
| Enter/Space on a focused row opens the card (row is a button, tab-reachable) | ppl:133-166 | none (row is not focusable) | in work (absent) | Keyboard reach of member rows; belongs to the keyboard work | M |
| `aria-expanded`/`aria-haspopup` on the row | ppl:138-150, 183-187 | n/a | absent | No accessibility tree states in native | - |
| Presence asked from the server when a card opens (`presence_get`) | PC:63-74; srv:3183 | n/mem:208-213 | present | - | - |

### PersonCard.svelte — the card (with UserCard.svelte)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Where a card can be opened from: members list, message author name (click), author face, @mention in text, DM row (hover; menu on right click), voice occupant, poke avatar, inbox entry (hover), ephemeral author | Mem:73; Chat.svelte:776, 784; Rich.svelte:34; Sidebar.svelte:157, 487; Pk:51; Inb:91; Ephemeral.svelte:39, 45 | members list only: n/mem:199-205 (the only place `MenuKind::Member` is made; n/ui:600) | partial | In native a person can be acted on only from the members pane (and only if among the 500 drawn). No card from chat authors, mentions, DM rows, voice occupants (those open the volume popover, n/side:513-530), pokes | M (card is drawn inline via `menu_here`; needs a floating variant via `menu_view` with `at: Some(..)`, n/dlg:923) |
| Card placement: beside the person (right, else left, else below/above), follows scroll/resize, arrow pointing at the person | PC:142-198, 476-483 | n/mem:127-139; n/dlg:973-999 | partial | Inline popover under the row; no arrow; cut by the scrolling list (noted as "shortcut" n/dlg:988) | M |
| Card header picture band: uploaded card picture, else worn skin, else the key's own pattern | UC:57-63; PC:361, 382-385 | none | in work (absent) | No band at all (cases/skins work) | L |
| Avatar 64 px in the card, speaking ring, dimmed when away | UC:65-67 | none | absent | Native card has no avatar | S: `parts::avatar(Face{size:64.0,..})` at the top of `member_card` (n/mem:253) using `self.face(key,user)` and `self.levels` |
| Name; "(you)" suffix on one's own card | PC:378 (`people.nameYou`); UC:69 | n/mem:259-268 | present | - | - |
| Name is selectable text | UC:69 (`selectable`) | n/mem:259 (`parts::words`) | partial | Not verified selectable in the popover; no copy-name action on either side | - |
| Short key `abcd·efgh` in mono | PC:379; UC:71; util.ts:130 | n/mem:247-251, 269 | present | - | - |
| Full key as tooltip on the short key | UC:71 `title={fullKey}` | none | present | built with this inventory | |
| Role word in the card (moderator/admin/owner) or "timed out" | PC:386; UC:72 | none (role only on the list row) | absent | - | S: append `small(role_label(m.role)/t("people.timedOut"))` to the `.who` column at n/mem:269, same rule as web (`> Regular`) |
| Group swatches in the card, tooltip = group name | PC:387; UC:73-75 | none in card (groups appear only as checkboxes for managers, n/mem:496) | absent | - | S: reuse `parts::swatch` row as in n/mem:117-123 |
| Status line: "In {channel}, sharing a screen" | PC:83 (`people.status.sharing`) | none (grep `people.status`: nothing) | absent | No status line in native card | S (all status rows together): compute in `member_card` from `state.voice.get(user)` (`channel`, `screen`), `self.levels`, `m.online`, `presence.active_at`; keys `people.status.*`; ~40 lines after n/mem:270 |
| Status line: "In {channel}, speaking" (only when in the same call) | PC:56-57, 84 (`people.status.speaking`) | none | absent | as above | S (same change) |
| Status line: "In {channel}" / "In a voice channel" (channel not visible) | PC:82, 85 (`people.status.inVoice`, `people.status.voice`) | none | absent | as above | S (same change) |
| Status line: "No longer a member" | PC:87 (`people.status.gone`) | none; card returns empty for a non-member (n/mem:230) | absent | Native cannot show a card for someone who left | M |
| Status line: "Not connected" | PC:88 (`people.status.notConnected`) | fact row "Connected: no" (n/mem:291) | partial | Different wording/place | S (same change as status line) |
| Status line: "Online" / "Idle for {time}" (idle ≥ 1 min, from fresh presence only) | PC:89-91 (`people.status.online`, `people.status.idle`) | fact rows "Connected for", "Idle for / active now" always shown on the card (n/mem:272-293) | partial | Same facts, shown as a table not a line | S (same change) |
| Live colour for the status line while in voice | UC:79, 153-155 | none | absent | - | S (same change, `th.live`) |
| Button "Message" (opens/starts the DM; switches server; closes drawer). Shown if they are a member and server has `dm` | PC:298-306, 407-411 (`people.message`); srv:3365 (`dm_open`) | n/mem:352-358, 711-739 | present | - | - |
| Button "Poke" (only if online and server has `poke`), toggles a text field | PC:412-422 (`people.poke`) | n/mem:239, 360-371 | present | - | - |
| Poke field: placeholder "Say why (optional)", maxlength 100, autofocus, Enter sends, "Poke" send button | PC:438-458 (`people.poke.placeholder`, `people.poke.send`); protocol.ts:601 | n/mem:372-399 (`MAX_POKE_TEXT`) | present | - | - |
| Poke request: signed `poke` frame `{to,id,ts,text,sig}`; line trimmed, cut, refused locally if it has control/bidi characters (`people.poke.badText`) | srv:3382-3397 | n/mem:601-624; n/ui:197-206; n/net:2176; core/src/session.rs:466 | present | - | - |
| Notice "You poked {name}." on `poked` | srv:1140-1143 (`people.poke.sent`) | n/ui:1540-1548 | present | - | - |
| Notice "Could not poke {name}: {reason}" on error | srv:1447 (`people.poke.failed`) | n/ui:1855-1866 | present | - | - |
| Own card: button "Edit profile" → settings, profile tab | PC:395-397 (`people.editProfile`) | none | absent | - | S: in `member_card` when `mine`, push `item("card-profile","pencil",t("people.editProfile"),false).on_press_tx(|s,tx|{ s.menu=None; let d=SettingsDialog::new(s); s.open(Dialog::Settings(d),tx); })` (as n/side:741; `Tab::Profile` is the default) |
| Own card: button "Collection" with count of waiting cases (if `cases_switch`) | PC:398-405 (`people.collection`, `cases.waiting`) | none | in work (absent) | No collection in native | L (part of cases) |
| "More about {name}" (⋯) button opens the menu from the card | PC:315-319, 424-435 (`people.more`) | n/a: native shows card and menu as one list | present (merged) | - | - |
| Per-person volume slider (0–MAX_VOLUME %, step 5) in the card while in the same call; label "{name}: {percent} %" | PC:459-473 (`sidebar.volume.label`) | n/dlg:1001-1045 (`volume_menu`), opened from the voice occupant row n/side:513-530 | partial | Exists, but as a −/+ popover on the occupant row, not in the person card; no slider | M (slider), S to also show the −/+ row in `member_card` when `in_voice` and in the same call |
| Card closes on Escape (menu first, then card), focus returns to the opener | PC:263-276 | n/ui:2815, 3040 (`cancel`) | present | Focus return not applicable | - |
| Card closes on a press elsewhere; a press inside pins it | PC:250-260 | n/dlg:951-970 (`on_any_press`) | present | - | - |
| Card/menu close when a dialog opens or the server disconnects/is removed | PC:133-137 | not found (menu is not cleared on status change; dialogs opened from the card do set `menu = None`) | partial | A card stays open if its server drops | S: in the `Update::Status` arm (n/ui:1154) clear `self.menu` when it is `MenuKind::Member{server,..}` for that server and status is not connected |
| Card label for screen readers "Card of {name}" | PC:365 (`people.card.label`) | none | absent | accessibility only | - |

### PersonCard.svelte — the menu (right click, or ⋯ in the card)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| "Show card" (first entry when the menu was opened by right click) | PC:321-325, 529-531 (`people.showCard`) | n/a (merged) | present (merged) | - | - |
| "Copy identity key" → clipboard; entry text turns to "Copied" | PC:327-329, 532-534 (`people.copyIdentity`, `common.copied`) | n/mem:402-412 | present | built with this inventory: says "Copied" | |
| "Connection details" expander (chevron), only if server has `presence` and they are a member | PC:535-539 (`people.connection`) | n/mem:294-306 (`native.people.details`) | present | Native shows connected/idle above the expander, the rest behind it | - |
| Presence re-asked every 4 s while details are open | PC:106-116 | n/ui:2183-2195 (every 4 s while any member card is open) | present | - | - |
| Fact: "Connected for" {span} | PC:551-555 (`people.connectedFor`) | n/mem:277-280 | present | - | - |
| Fact: "Idle for" {span} / "active now" | PC:556-559 (`people.idleFor`, `people.activeNow`) | n/mem:281-289 | present | - | - |
| Fact: "Connected: no" when offline | PC:561-564 | n/mem:291 | present | - | - |
| Fact: "Member since" {day}, full date as tooltip | PC:566-569 (`people.memberSince`) | n/mem:308 | partial | Date shown; no tooltip with the full date/time | S: n/a unless `fact_table` rows get `.help(time::full(p.joined_at))` (n/mem:744) |
| Fact: "Devices" {n} (when online) | PC:570-575 (`people.devices`) | n/mem:309-311 | present | - | - |
| Section headings "Connection" / "Voice" inside the facts | PC:547-549, 578 (`people.facts.connection`, `people.facts.voice`) | none | absent | One flat table | S: push `parts::section(t("people.facts.voice"), th)` before the voice facts at n/mem:312 (and `people.facts.connection` above when `p.voice` is some) |
| Fact: "In voice for" {span} | PC:580-583 | n/mem:318-321 | present | - | - |
| Fact: "Ping" {ms} / – | PC:584-587 | n/mem:322-327 | present | - | - |
| Fact: "Packet loss" ↑ {up} ↓ {down} in one line, tooltips "Sending"/"Receiving", full name as tooltip | PC:588-591, 499-510 | n/mem:328-329 (two rows, `native.people.lossUp/lossDown`) | present | Two rows instead of one; no tooltips | - |
| Fact: "Data rate" ↑/↓ per second | PC:592-595 | n/mem:330-337 (rows "Sending"/"Receiving") | present | Two rows | - |
| Fact: "Total" ↑/↓ bytes | PC:596-599 | n/mem:338-342 | present | Two rows | - |
| "Block" / "Unblock" (server has `dm`, not self) → `block {user,on}` | PC:606-611; srv:3428 | n/mem:413-437 | present | - | - |
| "Make admin" (I am owner, not self, they are not admin) → action `role` | PC:612-615; srv:3259 | n/mem:439-466 | present | - | - |
| "Remove admin" → role `regular` where the server has that role, else `member` | PC:616-619 | n/mem:454 | in work (partial) | Native always demotes to `Role::Member`, i.e. to guest on a server with `regular` | S: n/mem:454 `Role::Member` → `if has_regular { Role::Regular } else { Role::Member }`, with `let has_regular = s.has("regular") || state.members.values().any(|m| m.role == Role::Regular);` near n/mem:237 |
| "Make member" / "Remove member" (regular ↔ guest): server has `regular`, I am mod or above, they are below me and at most regular | PC:621-631 (`people.makeRegular`, `people.removeRegular`) | none (grep `makeRegular`: nothing) | in work (absent) | No way to make a guest a member in native | S: new block after n/mem:466: `if has_regular && !mine && me.role >= Role::Mod && m.role < me.role && m.role <= Role::Regular` → item with `Action::Role{role: if m.role==Role::Member {Role::Regular} else {Role::Member}}` (~25 lines) |
| "Make moderator" (I am owner/admin, server has `mod`, they are guest/member below me) | PC:632-636 | n/mem:467-494 | present | - | - |
| "Remove moderator" → `regular` where available, else `member` | PC:637-641 | n/mem:482 | in work (partial) | Always `Role::Member` | S: same `has_regular` change at n/mem:482 |
| "Groups" heading + a checkbox per group (owner/admin, when groups exist) → action `group_member`; checkbox settles back if the server refuses | PC:643-659; srv:3467; util.ts `settle` | n/mem:495-518 | present | Native additionally requires feature `acl`; shows at most 64 groups; checkbox simply follows server state | - |
| "Give cases…" (owner, `cases_switch`, cases on) → gift dialog | PC:660-664 (`people.giveCases`) | none | in work (absent) | - | M (with GiftCases) |
| "Mute in voice" / "Allow to speak again" (they are in voice and I outrank them) → action `voice_mute` | PC:665-670; srv:3309 | n/mem:520-546 | present | Both clients offer moderation to anyone who outranks (web `canModerate` is `rank >= 1`, srv:697-699, so also to a `regular` over a guest; native `me.role > m.role`, n/mem:244) | - |
| "Disconnect from voice" → action `voice_kick` | PC:671-673; srv:3313 | n/mem:547-555 | present | Native draws it as danger | - |
| "End timeout" (while timed out) → action `timeout {until:null}` | PC:675-678; srv:3286 | n/mem:557-575 | present | - | - |
| "Time out…" → moderate dialog | PC:679-683 | n/mem:576-593 | present | - | - |
| "Kick from server…" (danger) → moderate dialog | PC:684-686 | n/mem:576-593 | present | - | - |
| "Ban…" (danger) → moderate dialog | PC:687-689 | n/mem:576-593 | present | - | - |
| Menu keyboard: ↑ ↓ Home End walk the entries, first entry focused on open | PC:241-243, 279-288 | none | in work (absent) | Menus are pointer-only (keyboard work) | M |
| Menu placement at the pointer / under the anchor, kept inside the window, max 288 px wide, scrolls | PC:200-214, 804-808 | n/dlg:951-999 (max_h 560, scroll) | present | - | - |

### Moderate dialog (Dialogs.svelte, reached only from the person menu)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Titles "Time out / Kick / Ban {name}" and lead text | Dlg:509-527 | n/dlg:1580-1602 | present | - | - |
| Ban: hint "joined via invite (by {name})" from `member_info` | Dlg:52-57, 528-534 | n/dlg:146-151, 898-915, 1603-1605 | present | - | - |
| Timeout durations: 10 min, 1 h (default), 1 day, 1 week, 4 weeks | Dlg:536-546 | n/dlg:1606-1613, 160 | present | Segments instead of a select | - |
| Ban durations: until lifted (default), 1 h, 1 day, 1 week | Dlg:539-544 | n/dlg:1614-1619 | present | - | - |
| Ban: purge messages (nothing / hour / day / week / all) | Dlg:548-558 | n/dlg:1637-1655 | present | - | - |
| Ban: checkbox "block address" | Dlg:559-562 | n/dlg:1656-1670 | present | - | - |
| Reason field, max length = server limit `reason`, autofocus | Dlg:564-574 | n/dlg:1672-1685 | partial | Fixed cap of 200 characters instead of the server's `limits.reason`; not verified autofocused | M: core `Limits` (core/src/wire.rs:520-570) has no `reason` field; add it there (with a test line in core/tests/damaged.rs) and use it instead of `200` at n/dlg:1678 |
| Cancel button | Dlg:576 | none (only the ✕ in the title, n/dlg:1272, and Escape) | partial | No "Cancel" button | present | built with this inventory | |
| Submit (danger) → action `timeout` / `kick` / `ban {until,reason,purge,block_addr}` | Dlg:577-584; srv:3286-3302 | n/dlg:1687-1714 | present | Web also re-asks `bans_get` after a ban (srv:3301); native does so only inside the Moderation dialog | - |

### Avatar.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Picture if there is one; falls back if it fails to load | Av:54-55 | n/parts:507-508 | present | - | - |
| Face (`*_*`) from the key when there is no picture and faces are on | Av:26, 56-57 | n/parts:514-516; native/src/ui/theme.rs:773 | present | - | - |
| Initials when faces are off (setting) | Av:58-59 | n/parts:517, 559-570; settings.rs:1594 | present | - | - |
| Mouth moves every 130 ms while speaking | Av:27-36 | theme.rs:770-783 | present | - | - |
| "Less motion" setting stops the moving mouth | Av:29 (`lessMotion`) | none (grep `motion` in store.rs: only screen hint) | in work (absent) | No less-motion preference in native (settings work) | S once the pref exists |
| Background colour from the key (hue 20–200) | Av:39 | n/parts:513 (`person(face.user)`) | present | - | - |
| Speaking ring in the accent | Av:94-96 | n/parts:526-534 | present | - | - |
| Dimmed (0.45) when away | Av:98-100 | n/parts:504-506 | present | - | - |

### Pokes.svelte (and the poke hooks)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Poke notices pinned top-centre, over everything, from every server | Pk:9, 48-71, 76-86 | n/mem:628-707 | present | - | - |
| Title "{name} pokes you" / "… on {server}" when several servers | Pk:55-59 | n/mem:645-652 | present | - | - |
| The poke's line, as plain text | Pk:60-62 | n/mem:659-662 | present | - | - |
| Sender avatar; it is a person (hover/click opens their card, right click the menu) | Pk:51-53 | n/mem:672-682 | partial | Avatar drawn, but not pressable | S/M: make it open the DM (`open_dm`) or, once a floating card exists, the card |
| "Dismiss" button; also marks the inbox entry read | Pk:64-69 (`sidebar.dismiss`) | n/mem:684-696 | partial | Dismisses; there is no inbox entry to mark | - (inbox in work) |
| At most 4 kept per server; ids seen kept (200) so a repeat does not ring | srv:360-364, 3403-3416 | n/ui:187-189, 272-294 | present | Native also draws at most 8 in all (n/mem:638) | - |
| Incoming poke checked: signature by sender for me, length, characters, not from a blocked person | srv:3403-3411 | core/src/session.rs:1153; n/ui:272-283 | present | - | - |
| Sound cue "poke" | app:512 | n/ui:1908, 2016; n/net:281-298 | present | Native rings at most every 2 s (n/ui:193) | - |
| Desktop notification "{name} pokes you · {server}", body = line or "Someone wants your attention." (when notifications on and window not focused); click focuses and selects the server | app:524-535 | n/ui:1909-1925 | present | - | - |
| Taskbar/window attention (flash/blink) per the attention setting | app:385-392, 513 | none (grep `attention`, `flash`: nothing) | in work (absent) | Settings work; no flash in native | M |
| Poke added to the inbox list | app:514-524 | none | in work (absent) | No inbox | - |
| Case news notice ("N cases came", Show / Dismiss) | Pk:12-17, 22-47 | none | in work (absent) | Cases | M |

### Inbox.svelte, inbox.ts, inbox.svelte.ts (the bell)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Bell button in the channel header, tooltip "Notifications" | Inb:50-64; Chat.svelte:716 | none (grep `inbox`, `chat.inbox` in native/src: nothing) | in work (absent) | No inbox at all in native | L (whole inbox) |
| Unread count badge on the bell (99+) | Inb:61-63 | none | in work (absent) | - | (L) |
| Panel "Notifications" (popover, closes on outside press/Escape) | Inb:66-73 | none | in work (absent) | - | (L) |
| "Mark all as read" (disabled when none unread): marks entries and tells the server each mentioned/DM channel is read | Inb:76-78; app:500-507 | none | in work (absent) | - | (L) |
| "Clear" (disabled when empty) | Inb:79-81; inbox.svelte.ts:62 | none | in work (absent) | - | (L) |
| Empty text "Nothing yet. Mentions, direct messages, pokes and reactions…" | Inb:83-84 | none | in work (absent) | - | (L) |
| Entry kinds: mention, direct message, poke, reaction to my message (with emoji) | Inb:17-22, 94; inbox.ts:8 | none as a list. The events themselves exist as notifications/unread marks (n/ui:1554-1700) | in work (absent) | - | (L) |
| Entry: avatar, "{name} mentioned you / wrote to you / poked you / reacted with {emoji}" | Inb:92-94 | none | in work (absent) | - | (L) |
| Entry: where ("#channel · server", "a direct message · server", "on server") and when (time today, else day+time) | Inb:26-41, 95 | none | in work (absent) | - | (L) |
| Entry: snippet (140 chars, one line) | Inb:96; inbox.ts:34, 52-56 | none | in work (absent) | - | (L) |
| Entry: unread dot | Inb:98 | none | in work (absent) | - | (L) |
| Click an entry: marks it read, switches server, jumps to the message | Inb:43-46; app:487-496 | none | in work (absent) | `jump` exists (n/chat:1127) | (L) |
| Hover an entry opens the sender's card; right click their menu | Inb:91 | none | in work (absent) | - | (L) |
| Entries kept per identity in storage (100 max, fair between servers), validated on load | inbox.svelte.ts:14-29, 66-70; inbox.ts:32, 65-79, 135-147 | none | in work (absent) | Would live in native/src/store.rs | (L) |
| Mention/DM entries read when their channel is read | inbox.svelte.ts:41-43; app:156 | none | in work (absent) | - | (L) |
| Reaction taken back removes its entry; deleted message removes its entries; removed server removes its entries | inbox.svelte.ts:36-38, 54-60; app:157, 450, 716 | none | in work (absent) | - | (L) |

### NewDm.svelte and direct messages

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| "New direct message" dialog, opened by the + in the DM section | NDm:44; Sidebar.svelte:200; Dlg:502-503 | none (no `Dialog` variant, n/ui:547-562; grep `sidebar.dm`: nothing) | in work (absent) | A DM can only be started from a member card ("Message", n/mem:352) | M |
| Search field "Find a member" (max 64, autofocus), filters by name, case-insensitive | NDm:46-54, 21 | none | in work (absent) | - | (M) |
| List: everyone on every connected server with `dm`, except oneself and people who left; online first, then by name; server name headings when several servers | NDm:15-27, 57-66 | none | in work (absent) | - | (M) |
| Row: avatar (dim when offline) and name | NDm:62-65 | none | in work (absent) | - | (M) |
| Enter picks the first match | NDm:36-41 | none | in work (absent) | - | (M) |
| "Nobody found." | NDm:67-69 (`sidebar.dm.nobody`) | none | in work (absent) | - | (M) |
| Picking opens the conversation: existing DM selected, else `dm_open {user}` | NDm:29-34; srv:3365-3373 | n/mem:711-739 (`open_dm`, reachable from the card) | partial | The request and the switch exist; only the dialog is missing | (M) |
| Who may start a DM: anyone to anyone where the server has `dm`; the peer's `dm_policy` and blocks are the server's to enforce (error shown as notice) | NDm:19; srv:3428-3433 | n/mem:352 (`dm && !mine`); n/dlg:1567 (`DmPolicy`) | present | - | - |
| DM list in the sidebar with unread mark (context for this slice; the list is Sidebar.svelte) | Sidebar.svelte:150-200 | n/side:169-232 (per server, newest first, max 200, unread dot) | in work (partial) | No + button, no all-servers list, no hover card on a row | - |
| Archive / unarchive a conversation (`dm_archive {channel,on,seq}`) | Sidebar.svelte (`sidebar.dm.archive*`); srv:3422-3425 | none (no `DmArchive` in core/src/wire.rs:174-185 either) | in work (absent) | Needs the request in core as well | M |

### FileBrowser.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Entry: server menu "Files" (when any channel is managed) | Sidebar.svelte:234 | n/side:771-779 | present | - | - |
| Entry: per-channel files button on hover (opens at that channel) | Sidebar.svelte:385 | n/side:268-280 | present | - | - |
| Title "Files" / "Files, {used} of {quota}" (GB with one decimal above 1e9) | FB:208-213 | n/dlg:2590-2599 | present | Size formatting by `chat::size` | - |
| Channel tree: every non-DM channel with chat where I hold `manage_messages` (text and voice-with-chat), icon hash/lock/speaker | FB:15, 255-259; srv:683-686 | n/dlg:2600-2605, 2627 | partial | Text channels only (`channels_of(ChannelKind::Text)`), so files of a voice channel's chat cannot be managed; icon is always `hash` (no lock, no speaker); also the same filter in `open_files` n/dlg:788-795 | Lock icon is S: carry `c.restricted` in the `channels` vec (n/dlg:2600-2605) and pass `"lock"` at n/dlg:2627. Voice channels are M: native has no `voice_text` (chat of a voice channel) anywhere (grep finds nothing), so there is nothing to jump to yet |
| Opens at the channel asked for, else the channel in view, else the first managed | FB:17-20 | n/dlg:787-806 | partial | Without a given channel, native takes the first managed text channel, not the one in view | S: in `open_files` (n/dlg:788) try `self.server(&d.server)?.selected` first when it is among the managed ones |
| Folder tree under the open channel, indented by depth, root shown as "/" | FB:59, 260-272 | n/dlg:2606-2619, 2653-2674 | present | Root is the channel row itself (no separate "/" node) | - |
| Click a channel: lists it (`files_list {channel}`), goes to "/" | FB:46-48, 92-96; srv:2691 | n/dlg:2637-2651 | present | - | - |
| Path line "#channel /folder" | FB:279 | n/dlg:2869-2880 | present | - | - |
| Table columns Name, Size, Date, From | FB:294-299, 312-317 | n/dlg:2800-2818 | present | Native shows name on one line and "size · date · uploader" under it | - |
| File name tooltip with the whole name | FB:314 | none | absent | Long names are cut at 120 chars with no way to read the rest | S: `.help(e.name)` on the name at n/dlg:2805 |
| Sort by name / size / date / uploader by clicking the column head | FB:25-27, 64-74, 295-298 | n/dlg:2676-2702 (segmented control) | present | - | - |
| Sort direction toggles on a second click, ▲/▼ shown | FB:78-81, 206 | n/dlg:2681-2686 | partial | Fixed direction per key (name A–Z, size largest first, date newest first, uploader A–Z); no toggle, no arrow | S: add `sort_up: bool` to `FileBrowser` (n/dlg:282), toggle it in the `on_press` at n/dlg:2695 when `d.sort == i`, `entries.reverse()` after n/dlg:2686, append " ▲"/" ▼" to the label |
| Sub-folders listed first ("▸ name"), click opens | FB:62, 301-305 | n/dlg:2709-2733 | present | - | - |
| "No files here." / "This folder is empty. It disappears when you leave it…" | FB:76, 289-291, 323 | n/dlg:2757-2766 | present | - | - |
| "New folder" button → prompt "Name, inside {folder}", OK/Cancel, error `files.badFolder`; the folder lives only in the dialog until a file is put in, and is dropped when left empty | FB:22-23, 84-90, 122-131, 238-250, 285 | n/dlg:2881-2891, 617-637, 320-336, 673-766 | present | Prompt is an inline panel, not a modal | - |
| Upload button (only if the server takes uploads and I hold `attach`) → file picker, multiple | FB:53, 280-286, 193-198 | n/dlg:2618-2621, 2892-2897, 769-785 | present | Native tests `has("files")` + `attach`, not `limits.upload` | - |
| Drag and drop files onto the list uploads them into the open folder | FB:200-204, 277 | none (`on_drop_files` only on the chat, n/chat:1494) | absent | - | S: `.on_drop_files(move |s, paths, tx| if can_upload { s.upload_into(server.clone(), channel.clone(), folder.clone(), paths.to_vec(), tx) })` on `list` at n/dlg:2703 (same call as `files_upload_pick`, n/dlg:780) |
| Upload progress rows "{name} … NN%" | FB:38-43, 306-311 | n/dlg:2734-2756 | present | - | - |
| Upload goes into the open folder: one message per batch of `files_per_msg` with `dir` | FB:155-191 | n/chat:1258-1345 (`upload_into`, `folder_uploads_done`) | present | Native caps 50 queued at once (`chat.filesMost`) | - |
| Upload notices: "{name} is empty.", "{name} is larger than the {max} this server takes.", "That file is already attached.", "The upload failed.", "The message could not be sent." | FB:163-164, 175, 178, 188 (`files.fileEmpty`, `files.tooLarge`, `files.duplicate`, `files.uploadFailed`, `files.sendFailed`) | only `files.duplicate` (n/chat:1330); failures as "{name}: {why}" from the network thread (n/chat:1333) | partial | Empty and too-large files are not refused up front with the web's wording; `files.fileEmpty`, `files.tooLarge`, `files.uploadFailed`, `files.sendFailed` unused | S: in `upload_into` (n/chat:1268) read `std::fs::metadata(&path)` and `say_notice(tp("files.fileEmpty",..))` / `tp("files.tooLarge", [name, max])` before queueing, as `attach_eph` does at n/chat:2233-2241 |
| Notice shown inside the dialog | FB:288 | global notice only (n/ui:1142) | partial | Not verified that the global notice is drawn over an open dialog | S/M |
| Row "⋯" menu per file ("Actions for {name}") | FB:98-106, 319, 329-344 | icon buttons on each row (n/dlg:2820-2866) | present | Buttons instead of a menu | - |
| Download (saves under the file's name) | FB:334 (`files.download`) | n/dlg:2820-2826; native/src/ui/rich.rs:549-578 (save dialog, default ~/Downloads) | present | - | - |
| Rename → prompt prefilled with the name; error `files.badName`; action `file_move` (same folder, new name) | FB:111, 119-121, 336; srv:2708 | n/dlg:2838-2844, 608-616 | present | - | - |
| Move to… → list of folders (current disabled) + "New folder…" → action `file_move` | FB:136-139, 216-227, 337 | n/dlg:2845-2851, 653-733 | present | - | - |
| Show in chat → closes, jumps to the carrying message | FB:146-153, 339 (`files.showInChat`) | n/dlg:2827-2835 | present | - | - |
| Delete → confirm "Delete {name}" + hint → action `file_delete` | FB:141-144, 228-236, 341; srv:2713 | n/dlg:2852-2866 (`Then::DeleteFile`) | present | - | - |
| Who may rename/move/delete: own files; files of someone ranked below; and a guest may act on other guests' files (`mine < 1 && theirs === 0`); a former member counts lowest | FB:331; srv:689-695 | n/dlg:2769-2770 | partial | Native: own, or uploader gone, or uploader ranked strictly below. The "guest on guest" case is missing | S: n/dlg:2770 add `|| (me.role == Role::Member && uploader_rank.is_none_or(|r| r == Role::Member))` |
| List kept current: re-listed after a file message, a file change, a delete | srv:2703-2706 (`refreshFiles`) | n/dlg:873-896 | present | - | - |
| Lists forgotten when the dialog closes | FB:49; srv:2697 | dialog state dropped with the dialog | present | - | - |
| Validation rules: file name 1–255 bytes, no slashes; folder ≤ 8 levels of ≤ 64 bytes | lib/files.ts; FB:120-126 | n/dlg:340-362 | present | - | - |
| Limits: none on rows in web; native draws ≤ 2000 files, ≤ 500 folders, ≤ 200 channels, keeps ≤ 10 000 entries | - | n/dlg:416, 2603, 2768, 869 | present | - | - |

### GameMenu.svelte

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| "Games" button (gamepad) in the channel header, tooltip `games.menu`; not on voice channels | GM:60-73; Chat.svelte:717 | n/game:330-364; n/chat:1383 | present | Not checked whether native hides it on a voice channel's chat | - |
| Button in the accent while the menu is open or a game is on | GM:62-63, 176-179 | n/game:336, 351 | present | - | - |
| Button in the accent while waiting at a table (no game yet) | GM:63 (`app.waitingAtTable`) | none | absent | The window does not know it is waiting (the table lives in the network thread, n/net:507-518) | M (with the row below) |
| Waiting state: game name, "At your table: {here} of {seats} are here. Waiting for the others to join…", "Leave the table" | GM:76-81 (`games.waitingJoin`, `games.leave`); app:969-973 | none (grep `waitingJoin`, `games.leave`: nothing) | absent | After inviting or joining, the menu shows the list again; there is no way to see who is there or to leave the table (short of starting something else) | M: new `Update` from `n/net` on `table_seen` with users/seats, a `waiting` field on `Client`, a branch at the top of `games_menu` (n/game:389), `Cmd::LeaveTable` exists (n/net:228) |
| Game on: heading = game name | GM:83 | n/game:391 | present | - | - |
| Game on: "Turn the game's sounds off/on" | GM:84-86 | n/game:392-403 | present | - | - |
| Game on: "Close the game" | GM:87-89 | n/game:404-407 | present | - | - |
| No game: heading "Games" | GM:91 | n/game:410 | present | - | - |
| Tables off: hint "Games with others are switched off on this server." | GM:92-94 (`games.off`) | n/game:421-424 | present | - | - |
| Tables off: "Switch tables on" for owner/admin where `table_switch` → action `tables {on:true}` | GM:95-99; srv:3327-3334 | n/game:415, 425-433 | present | - | - |
| "Join the newest invitation here: {game}" (signed, not mine, a game I have, not at that table) | GM:27-40, 100-110 | n/game:417-420, 434-446 | present | - | - |
| One row per game: name + seats ("2 players" / "2 to 8 players"), radio-like pick | GM:44-47, 112-124 | n/game:448-480 | present | - | - |
| Picked game: description (`games.about.<id>`) | GM:127 | n/game:481 | present | - | - |
| Picked game: players stepper − n + (disabled at the bounds, tooltips "One player fewer/more") | GM:128-150 | n/game:482-521 | partial | Buttons are not disabled at the bounds (they just clamp) | S: `.opacity(0.5)` and no `on_press` when `n == game.min` / `n == game.max` in `step` at n/game:485 |
| Picked game: "Invite this channel" (only with tables) → `table_join`, then a signed message with the invitation in `meta` | GM:151-155; app:921-946 | n/game:522-529, 203-227; n/net:2199 | present | - | - |
| Picked game: "Play at this window" (hot seat) | GM:156-158; app:888-918 | n/game:530-535, 118-131 | present | - | - |
| Invitation text "{name} invites you to a game of {game} ({seats} players)…" in the user's language | app:940 (`games.invitationText`) | n/play:348-354 | present | built with this inventory: `games.invitationText` | |
| Notices when inviting/joining fails: "Games … switched off", "not connected" (localized) | app:923-925, 932-934, 956 (`games.off`, `core.conn.notConnected`) | n/game:217 (`native.game.off`); n/net:2220-2233 ("Not joined: …", English) | partial | "not connected" is said in the window's language now (built with this inventory); what a server refuses with is the server's own words | |
| Menu closes on outside press / Escape | GM:75 (`dismissable`) | n/dlg:951-970; n/ui:2815 | present | - | - |
| Seats and pick remembered for the session | app:92-93 | n/game:105-114 (`game_pick`, `game_seats`) | present | - | - |

### GameInvite.svelte (under a message)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Shown only for a message its author signed, not pending, whose invitation names this channel | GI:12; lib/game/invitation.ts:36-75 | n/game:44-49; n/play `Invitation::read_in` | present | - | - |
| "Join the game" button → `table_join {id,channel}` | GI:36-43; app:950-960; srv:1638 | n/game:764-781, 231-255; n/net:2205-2244 | present | - | - |
| Note "Games are switched off on this server." | GI:23 | n/game:51-52 | present | - | - |
| Note "This version of Schatter does not have that game." | GI:24 | n/game:53-54 (`native.game.noteMissing`: "This program does not have that game.") | present | - | - |
| Note "Your invitation." | GI:25 | n/game:55-56 | present | - | - |
| Note "You are at this table." | GI:26; app:976-978 (true also while waiting) | n/game:57-60 (only once the game runs) | partial | While waiting for others, the joiner still sees "Join the game" | M (same waiting state as above) |

### GamePanel.svelte and lib/game/*

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Panel above the messages, as wide as the channel, at most 72 % of the window height less 96 | GP:25-31; Chat.svelte:736 | n/game:544-556, 626-628 | present | - | - |
| Title: "{game}: {n} players at this window" / "{game} with {names}" / "Watching {game}: {names}" | GP:142-148 | n/game:565-600 | present | - | - |
| "Sound on / Sound off" toggle in the panel | GP:183-185 | n/game:733-745 | present | - | - |
| "Close" button (leaves the table: `table_leave`) | GP:186; app:1041-1054; srv:1643 | n/game:746-749, 134-144 | present | - | - |
| Status line: starting / your turn + keys / player N + keys / moving / waiting; end text in accent | GP:150-159, 204 | n/game:571-608, 752-757 | present | - | - |
| Pointer move / down / up in game units; pointer captured while pressed | GP:65-75, 194-200 | n/game:632-654 | present | - | - |
| Wheel: one step per notch, one per 40 px of smooth scroll, ±10 at most | GP:77-90 | n/game:655-661; n/play `wheel` | present | - | - |
| Keys: arrows, space, Enter, Escape, letters and digits; not with Ctrl/Alt/Meta | GP:92-115 | n/game:681-697; n/play:404-419 | present | - | - |
| Key-up reported; keys released when focus leaves | GP:118-130 | n/game:669-680, 700-713 | present | - | - |
| Panel takes focus on open and on press | GP:37, 196 | n/game:162, 642 | present | - | - |
| Picture painted from the game's shapes (clear, rect, circle, line, polygon, text), bounded sizes | lib/game/shapes.ts:20-25, 121-200 | n/play `paint` (n/game:620-622) | present | - | - |
| Game language told to the game (en/de) | session.svelte.ts:128-129 | n/game:157-160 | present | - | - |
| Game sounds (ball, cushion, pocket, cue, cascade, fuse-chime, heavy-blast, drone-motor, flyover), respecting the toggle | session.svelte.ts:182-185; lib/game/sound.ts; runtime.ts:78 | n/game:299-320; n/net:2247 (`Cmd::GameSound`, `Bank`) | present | - | - |
| Game stops if it does not answer (3 s watchdog) / fails | session.svelte.ts:118, 130-135 (`games.ended.stuck`, `games.ended.failed`) | fuel in crates/game, reported as `Event::Stopped(why)` (n/play:184) | partial | Reason text comes from the game crate in English, not `games.ended.*` | S/M (map known reasons to `games.ended.stuck` / `.failed` where `Stopped` is taken, n/play:184) |
| End reasons: connection lost, tables switched off, table closed, server removed | app:121, 129-132, 714, 983 (`games.ended.lost/off/closed/removed`) | n/net:537, 1638-1673, 1793 (English literals), n/game:76-100, 189-201 | partial | Same events, hard-coded English; "server removed" not found | S: in `game_over` (n/game:189) and `tables_now` (n/game:98) translate before `play.end(..)`: keep the English `why` for the trace, map `GAMES_OFF` → `t("games.ended.off")`, "The table is closed." → `t("games.ended.closed")`, "The connection was lost…" → `t("games.ended.lost")` |
| Game starts when as many sit as the invitation says; first N are the seats, later ones watch | app:992-1031 | n/net (`AtTable`, `Started`, n/net:490-518, 2435); n/game:170-186 | present | - | - |
| Moves sealed and signed per seat, relayed with `table_send`; incoming `table_data` verified before the game sees it | session.svelte.ts:148-156; lib/game/seal.ts; srv:1503, 1651 | n/net `TableLink` (n/net:522-531); crates/game | present | - | - |
| Two shipped games: Pool (2), Schrottdrift (2–8), named in invitations by name + module SHA-256 | lib/game/games.ts:15-18 | n/play `GAMES` (n/play:264 ff.) | present | - | - |

### Cases: Collection.svelte, CaseOpening.svelte, GiftCases.svelte, ItemGrid.svelte, SkinBand.svelte, cases.ts, skin.ts, unbox.ts

Native has no UI for any of this (grep for `cases.`, `CaseOpen`, `skin`, `collection` in native/src finds nothing). The core already carries the wire: `Request::CaseOpen/CaseWear/CaseDrop` (core/src/wire.rs:307-320), `Action::Cases/CaseGift` (wire.rs:463-475), `Member.skin/card` (wire.rs:595-604), `CaseState` (wire.rs:676-730).

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Collection dialog (from own card, from the case news) | Collection.svelte:213; PC:399; Pk:36-39 | none | in work (absent) | whole dialog | L |
| Open a case (button; "Open another"; asking state; 1 request `case_open`; gives up after a wait) | Collection.svelte:143-164, 233-235 | none (core: wire.rs:310) | in work (absent) | - | (L) |
| Opening scene: latch, strip, reveal; sound by tier; calm under less-motion | CaseOpening.svelte:48-90, 181-195; unbox.ts | none | in work (absent) | - | L |
| Reveal: tier, finish, pattern, heat, odds | Collection.svelte:220-227 | none | in work (absent) | - | (L) |
| Refusals said: no case, collection full ({max}), cases off, no answer, other | Collection.svelte:141, 177-186, 251-253 | none | in work (absent) | - | (L) |
| Count of unopened cases held | Collection.svelte:244 | none | in work (absent) | - | (L) |
| Odds table per tier | Collection.svelte:257-259; skin.ts:10 | none | in work (absent) | - | (L) |
| Shelf of items (virtualised grid), count "N of max", filter by tier, order newest/rarest | Collection.svelte:274-295; ItemGrid.svelte:17-21, 99-124 | none | in work (absent) | - | (L) |
| Pick an item: large picture, facts, "Wear" / "Take off" (`case_wear`) | Collection.svelte:303-331 | none (core: wire.rs:312) | in work (absent) | - | (L) |
| Discard an item with confirmation (`case_drop`) | Collection.svelte:116-120, 320-332 | none (core: wire.rs:317) | in work (absent) | - | (L) |
| "Wear" straight after opening; "on your card" note | Collection.svelte:238-241 | none | in work (absent) | - | (L) |
| Preview of one's own card with what it shows (picture covers / wearing / plain), "Take off" | Collection.svelte:339-366 | none | in work (absent) | - | (L) |
| How cases are earned: minutes in voice, per-day cap, today's count, whether one's group earns, timer with progress (running/paused/done) | Collection.svelte:372-398 | none | in work (absent) | - | (L) |
| Gift cases (owner): member select (or fixed member from the person menu), count 1..limit, Give, result/refusal text | GiftCases.svelte:17-74; Dlg:363, 396-398 | none (core: wire.rs:472) | in work (absent) | - | M |
| Skin band on every card: generated picture by seed/tier/heat (5 tiers, finishes, foil/glare) | SkinBand.svelte; skin.ts:7-103, 487; UC:62 | none | in work (absent) | - | L |
| Case news notice at the top (time / gift), Show / Dismiss | Pk:22-47 | none | in work (absent) | - | M |

## Inventory: settings, dialogs, channel settings, moderation, changelog

Read in full: `client/src/components/{SettingsDialog,Dialogs,Modal,ChannelSettings,Moderation,Changelog}.svelte`, `client/src/lib/{settings.svelte,themes,look,colour,zoom,i18n.svelte,identity,changelog}.ts`; native `ui/settings.rs` (all), `ui/dialogs.rs` (state, behaviour, every dialog view, audit `describe`), `ui/i18n.rs`, `store.rs` (Prefs), parts of `ui.rs`, `ui/sidebar.rs`, `ui/theme.rs`, `offer.rs`, `desktop.rs`, `core/src/identity.rs`, and Rune's modal/focus (`rune/src/el/focus.rs`).

Paths: **E** = `client/src/`, **N** = `native/src/`. Status: `present`, `partial`, `absent`, `in work (…)` (another session is building it; current state described), `n/a` (browser/Electron only, nothing to port). Size: S (<~50 lines, certain), M, L.

Things asked about that **neither** client has (so no row): delete account/identity, audit-log filters, role editing inside these dialogs (roles are set from the person card, another slice), categories of channels, kick/ban lists other than "Bans", invite "role" option. The invite options are expiry and uses only.

### Modal.svelte (frame of every dialog)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Escape closes | E components/Modal.svelte:18-22 | N ui.rs:2815, 3042-3059 (`cancel`); N ui/dialogs.rs:1242 (`modal_tx`) | present | | |
| Press beside the panel closes | Modal.svelte:50 | dialogs.rs:1240-1242 (`modal_tx(true, …)`) | present | | |
| Close button (x) with label `common.close` | Modal.svelte:54 | dialogs.rs:1258-1276 (`title`) | present | | |
| Tab / Shift+Tab kept inside the dialog (focus trap) | Modal.svelte:23-38 | dialogs.rs:1242; Rune `El::modal` traps focus (rune/src/el/focus.rs:581-603) | present | | |
| Focus goes into the dialog on open, back to where it was on close | Modal.svelte:41-45 | Rune modal (first text field, else first Tab stop; focus returns) | present | Native opens on the first text field; where there is none (confirm, moderation) the first Tab stop gets it, not the panel | |
| Background inert, veil | Modal.svelte:50, 63-74 | dialogs.rs:1243-1253 (`material::veil`) | present | | |
| Sizes: default 416, `wide` 520, `large` 720, `huge` 920; max height 720; content scrolls | Modal.svelte:76-100, 115 | dialogs.rs:1206-1221, 1230-1232 | partial | Widths differ from the web for the same dialog: invite 520 (web 416), notifications 520 (416), moderate 520 (416), groups 520 (416), server settings 520 (416), moderation 720 (web 520), channel settings 720 (web 520). The panel itself does not scroll; only some bodies do (server settings, moderate, groups have no scroll and are cut at 720 on a small window) | S: change the numbers in `dialog_view` (dialogs.rs:1207-1219); wrap bodies without a scroll in `.scroll(ScrollSpec::default())` |
| Dialog is `role=dialog aria-modal`, named by its title | Modal.svelte:51 | dialogs.rs:1229-1242 (modal `group` → dialog in Rune) | partial | No accessible name (`.label(title)`) set on the panel | S: `.label(...)` on the panel in `dialog_view` |

### SettingsDialog.svelte — frame and navigation

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Six pages: Profile, Voice, Screen, Messages, Look, About (`settings.tab.*`) | E components/SettingsDialog.svelte:54-67, 349-364 | N ui/settings.rs:18-25, 282-309 | present | | |
| Screen page only where sharing is possible (`voice.canShare`) | SettingsDialog.svelte:65 | settings.rs:282-289 (always listed) | partial | Page always shown (native can always share on a desktop; fine unless capture is unavailable) | S |
| Reopening lands on the page left last (until restart) | SettingsDialog.svelte:4, 69, 72-73 | settings.rs:42-51 (`tab: Tab::Profile` always) | in work (absent) | Add `last_settings_tab: Tab` to `Client`, set it in the tab `on_press` (settings.rs:295-307), read it in `SettingsDialog::new` | S |
| Opened on Profile from one's own card (`open: 'profile'`) | SettingsDialog.svelte:27; Dialogs.svelte:171; PersonCard.svelte:395 | — (no `people.editProfile` in native) | absent | Own card has no "edit profile" button; since native always opens on Profile only the button is missing (other slice) | S |
| Arrow keys / Home / End move between tabs; roving tabindex; `role=tablist/tab/tabpanel` | SettingsDialog.svelte:82-98, 349-366 | settings.rs:292 (`seg_option`, role `radio`, each a Tab stop) | in work (absent) | No arrow/Home/End handling, roles are radio not tab | S: `.on_key` on the `tabs` column mapping Up/Down/Left/Right/Home/End to `d.tab` |
| Dialog is `large` (720), page min height 600, nav 168 wide, sticky | SettingsDialog.svelte:346, 1011-1024 | settings.rs:281, 329-355; dialogs.rs:1219 | present | | |
| Narrow window: tabs above the page, three to a row | SettingsDialog.svelte:1031-1048 | — | absent | No narrow layout (desktop window; low value) | M |
| Mic test and monitoring stop on leaving the Voice page and on closing | SettingsDialog.svelte:74-78, 118-121 | settings.rs:303-306; ui.rs:2407-2431 | present | | |
| Shortcut to open settings | (button in sidebar only) Sidebar.svelte:674 | ui.rs:2849-2852 (Ctrl+,), sidebar.rs:696-742 | present | Native has a shortcut the web has not | |

### SettingsDialog — Profile

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Name field, max length = least `limits.name` of the servers (else 32), `autocomplete=nickname` | SettingsDialog.svelte:369-380; app.svelte.ts:843-846 | settings.rs:382-395 (`parts::cap(.., 32)` fixed) | partial | Limit fixed at 32 instead of the least `st.server.limits.name` (core `Limits.name`, wire.rs:520) | S: compute the least like `choose_picture` does (settings.rs:168-176) and cap with it |
| Save button appears once the name differs; Enter submits | SettingsDialog.svelte:123, 381-383, 221-224 | settings.rs:371-405 | present | | |
| Name checked before sending: `core.name.empty` / `core.name.long` / `core.name.invisible`, Save disabled, error under the field | SettingsDialog.svelte:125, 382, 385; util.ts:153-164; protocol.ts:720-730 | settings.rs:155-163 (trim only) | absent | No port of `nameProblem` (NAME_SPACE / NOT_IN_NAMES tables) anywhere in native or core; a name the server refuses is sent, kept locally and "Done" is said | M (port the tables from protocol.ts to core, then S in the UI; the same check is missing in create channel, rename channel, rename server, new group) |
| Name sent to every connected server (`set_name`), kept locally | app.svelte.ts:849-860 | settings.rs:160-162; net.rs:1866-1881 (`Request::SetName`) | present | Native says `common.done` as a notice | |
| Avatar shown at 56 px | SettingsDialog.svelte:387 | settings.rs:375, 409-419 | partial | Native shows the picture the *active server* has for me (`self.face(key,&id)`), not the copy kept locally; with no server in view there is no picture and no Remove button | S: fall back to `self.store.avatar()` |
| Choose picture (PNG/JPEG/GIF filter), prepared for the strictest server, sent with `set_avatar` | SettingsDialog.svelte:388, 392-399, 183-194; app.svelte.ts:757-770 | settings.rs:167-210, 421-428, 1641-1702; net.rs:1901-1914 | present | File dialog has no type filter (`FileDialogOptions::default()`); a wrong type is refused afterwards with `core.picture.type` | S |
| Remove picture (only when there is one) | SettingsDialog.svelte:389-391 | settings.rs:429-434 | present | see avatar row | |
| Hint `settings.picture.hint`; error under the row | SettingsDialog.svelte:401-402 | settings.rs:442; error as notice settings.rs:206 | present | Error is a passing notice, not a line under the row | |
| Card picture: band preview (picture or worn skin), Choose, Remove, hints `settings.card.hint/hintSet`, error; only where a server offers it (`cardOffered`); `set_card` | SettingsDialog.svelte:196-219, 405-422; app.svelte.ts:804-830; look.ts:45-68 (`cardCut`, `fitsCard`) | core/src/wire.rs:303 (`Request::SetCard` exists, unused by native) | absent (belongs with cases/collection/skins, in work) | Whole section: `cardCut` port, local copy, request, band preview | M |
| Identity heading, explanation with term tip (`settings.identity.about`, `keyTip`) | SettingsDialog.svelte:425-430 | settings.rs:446-457 | present | | |
| Public key shown short (`shortId`), full key as tooltip, term tip `pubKeyTip` | SettingsDialog.svelte:432-437 | settings.rs:365-369, 463-475 | partial | No tooltip with the full key | S: `.help(id.clone())` on the mono text |
| Copy key to clipboard, button turns to "Copied" | SettingsDialog.svelte:226-228, 438 | settings.rs:478-482 (`tx.copy`, notice `common.copied`) | present | Feedback is a notice instead of the button's label | |
| Export identity: file `schatter-identity-<8 hex>.json`, `{type:'schatter-identity', v:1, secret, name}` | SettingsDialog.svelte:230-240, 441; identity.ts:83-86 | settings.rs:213-237, 489-509; core/src/identity.rs:111-122 | present | Native writes the file private (0600) and shows where `identity.json` is kept (`native.identity.file`) | |
| Import identity from file (.json filter); error `core.identity.notFile` (not JSON / wrong type) or `core.identity.damaged` (bad secret); name kept if file has none or an unusable one; status line `settings.identity.imported` | SettingsDialog.svelte:242-256, 442-453; identity.ts:88-104; app.svelte.ts:1064-1081 | settings.rs:241-275; core/src/identity.rs:124-149; net.rs:1882-1900 | partial | (1) Every parse failure says `core.identity.damaged`, also where the web says `notFile` (only an unreadable file gives `notFile`). (2) Native requires `v == 1`, web does not look at `v`. (3) Web drops the locally kept avatar/card when the key changes; native keeps `avatar` and sends the old picture under the new identity on reconnect | S: (1) in settings.rs:271 map `Error::Identity(msg)` whose text starts with "not an identity file" to `core.identity.notFile`; (3) in net.rs `Cmd::SetIdentity` (1882) when `identity.id() != self.identity.id()` call `self.store.save_avatar(None)` and set `self.avatar = None` |
| Leaves voice on import, reconnects everywhere as the new identity | app.svelte.ts:1067 | net.rs:1888-1899 | present | | |

### SettingsDialog — Voice

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| "No voice in this browser" / "needs HTTPS" hint | SettingsDialog.svelte:457-461 | — | n/a | | |
| Microphone select: system default + devices (`settings.voice.microphone`, `systemDefault`, `microphoneN`); default `''`; reacquires input | SettingsDialog.svelte:462-472; settings.svelte.ts:100 | settings.rs:617-645, 660 (`Cmd::Devices`), store.rs:133, 186 | present | Native lists by name, at most 16 | |
| Output device select | — | settings.rs:646-656, 925 (`native.device.output`) | present (native only) | | |
| Mode: when I speak / always / push to talk (`settings.voice.vad/open/ptt`), default `vad` | SettingsDialog.svelte:474-514; settings.svelte.ts:104 | settings.rs:579-616, 661; store.rs:126, 182 | present | | |
| PTT: hint + key button, "Press a key", Escape cancels; default `Backquote` | SettingsDialog.svelte:516-524, 334-341; settings.svelte.ts:107 | settings.rs:662-689, 1134-1149; store.rs:128, 183 | partial | (1) A modifier alone (Ctrl, Shift, Alt, Caps Lock) cannot be the key in native (`key_name` → None, settings.rs:1140), web takes any `e.code`. (2) Key shown raw (`space`, `f8`), web shows `settings.keyName.*` / upper-case letter | (2) S: map `"space"` → `t("settings.keyName.space")`, single letters upper-cased, at settings.rs:663-667. (1) M (Rune key events for bare modifiers) |
| "Always" hint (`settings.voice.openHint`) | SettingsDialog.svelte:525-527 | settings.rs:690-691 | present | | |
| "No gate here" hint (`settings.voice.noGate`) | SettingsDialog.svelte:529-531 | — | n/a | Native always has its gate | |
| Gate threshold on the level meter: −70…−10 dB, step 1, default −45; value shown in dB with tip | SettingsDialog.svelte:532-552; settings.svelte.ts:13-14, 105 | settings.rs:112-128, 741-764, 943-1005; native/crates/gate/src/lib.rs:68-70, 183-185 | partial | Eleven steps only: −30 − 4·sensitivity, i.e. −70…−30 dB in 4 dB steps, default −54 dB (sensitivity 6). The upper 20 dB of the web's range (−30…−10) cannot be set | M (gate crate takes a sensitivity, not a level) |
| Live level bar, accent while open | SettingsDialog.svelte:538-541, 1248-1260 | settings.rs:954-977 | present | | |
| Level hint: idle / voice / noise (`settings.voice.levelIdle/levelVoice/levelNoise`) | SettingsDialog.svelte:553-559 | settings.rs:766-773 (`levelIdle` / `native.mic.level`) | present | Own wording (`native.mic.level`) in place of `levelVoice`; `levelNoise` cannot occur | |
| Hold after speech: 100…1500 ms, step 50, default 300; label with value and tip | SettingsDialog.svelte:560-576; settings.svelte.ts:106 | settings.rs:130-144, 700-796; gate lib.rs:61-66 | present | | |
| Microphone test start/stop (hidden while in a call) | SettingsDialog.svelte:580-585 | settings.rs:1009-1032 (`Cmd::MicTest`) | present | | |
| "Hear myself" checkbox, disabled unless testing or in a call | SettingsDialog.svelte:586-595 | settings.rs:1033-1046 (`Cmd::Monitor`) | present | | |
| Voice error under the test (`voice.error`) | SettingsDialog.svelte:597 | notices (`native.device.*`), ui.rs:1295 | partial | Shown as a passing notice, not in the dialog | S |
| Join voice muted (default off) | SettingsDialog.svelte:599-602; settings.svelte.ts:122 | settings.rs:798-809; ui.rs:2267; store.rs:116 | present | | |
| Noise suppression (default on, tip) | SettingsDialog.svelte:607-612 | settings.rs:827-842 (`gate.clean`) | present | | |
| Echo cancellation (default on, tip) | SettingsDialog.svelte:613-618 | settings.rs:843-857 (`Cmd::EchoCancellation`); store.rs:118 | present | | |
| Automatic gain (default on, tip) | SettingsDialog.svelte:619-624 | settings.rs:858-873 (`gate.level`) | present | | |
| Tones on/off (default on) | SettingsDialog.svelte:629-632 | settings.rs:874-885; store.rs:108 | present | | |
| Tone volume 0.05…1 step 0.05, default 0.6, plays the join tone when chosen; only while tones are on | SettingsDialog.svelte:633-649; settings.svelte.ts:110 | settings.rs:886-918; store.rs:109, 171 | present | | |
| Hint under tones (`settings.tones.hint`) | SettingsDialog.svelte:650 | — | absent | | S: `tones = tones.child(parts::hint(t("settings.tones.hint"), th))` after settings.rs:918 |
| Global keys for mute and deafen (desktop only): capture button, "Press a key", Escape cancels, "None" button clears | SettingsDialog.svelte:653-669, 293-333 | settings.rs:1049-1131, 1150-1169; desktop.rs:400-417, 442-480 | present | Named `ctrl+alt+KeyM` (global-hotkey) instead of `Control+Alt+M` | |
| Key rules: needs Ctrl/Alt/Super or F1–F24; hint `settings.keys.rules` with Super tip; deafen tip | SettingsDialog.svelte:293-302, 659-661, 676-680 | desktop.rs:442-470; settings.rs:1065-1075, 1120-1130 | present | | |
| "This key cannot be used" (`settings.keys.unusable`) for a key without modifier | SettingsDialog.svelte:325-327, 672-673 | settings.rs:1157-1160 (waits on silently) | absent | | S: field `unusable: Option<bool>` in `SettingsDialog`; in `captured` when `global_name` is None but `key_name(&e.key)` is Some set it and end the capture; show `parts::hint(t("settings.keys.unusable"))` in `global_keys` |
| "Taken" hint when the system refuses the key; the key held before stays registered and stored | SettingsDialog.svelte:304-316, 670-671 | settings.rs:1082, 1115-1117; ui.rs:1023-1036 | partial | The refused key is stored anyway (prefs) and the one before is lost; `refused` is only filled while the dialog is open (not on start) | S: in `captured` keep the previous value, after `take_keys()` if `d.refused` holds the new name restore it and call `take_keys()` again, keeping a `taken` mark for the row |
| Keep running in the tray when the window closes | (Electron tray, desktop/) | settings.rs:929-937 (`native.tray.keep`) | in work (present, native only) | | |

### SettingsDialog — Screen

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| What is shared: text and code / games and video (default `detail`), hint | SettingsDialog.svelte:685-714; settings.svelte.ts:127 | settings.rs:1175-1192, 1288-1289; store.rs:136 | present | | |
| Resolution 720p/1080p/1440p/source (default 1080), tip | SettingsDialog.svelte:716-726 | settings.rs:1193-1215 | present | | |
| Frames per second 15/30/60, kept per kind (default 30 detail, 60 motion), tip | SettingsDialog.svelte:727-736, 268-273; settings.svelte.ts:125-126 | settings.rs:1216-1240; store.rs:139-140 | present | | |
| Bitrate: automatic or 2/4/6/8/12/16 Mbit/s (default 0 = auto), tip | SettingsDialog.svelte:738-748; settings.svelte.ts:25 | settings.rs:1241-1263; store.rs:285 | present | | |
| "Up to N Mbit/s" from table × 1.5 for motion, under 0.9 × server's `screen_mbit` (20 default) | SettingsDialog.svelte:264, 749; settings.svelte.ts:146-155, 222-232 | settings.rs:1264-1280, 1325-1328; net.rs:362-380 | present | | |
| "Sending now: …" while sharing (`settings.screen.now`) | SettingsDialog.svelte:750-752 | ui/sidebar.rs:677 (stats under the share button only) | absent | | S: in `screen_tab` after the `upTo` hint: `.children(self.share_stats.as_ref().map(|s| parts::hint(tp("settings.screen.now", &[("detail", &super::share_detail(s))]), th)))` (`share_detail` is at ui.rs:3063) |
| Sound of the share by program (`ShareSound`) on this page | SettingsDialog.svelte:753; settings.svelte.ts:84, 189 | dialogs.rs:1047-1200 (right-click menu of the share button), store.rs:149, 289-300 | partial | Same capability, but only in the share menu, not in the settings | M |
| Running share follows a changed setting | SettingsDialog.svelte:283-286 | ui.rs:1081-1104 (`share_follows`) | present | | |
| GPU encoding switch + restart hint (Linux Electron) | SettingsDialog.svelte:275-281, 754-763 | — | n/a | Chromium flag; native encodes its own way | |
| What is shown / pointer in the picture | — | (share menu) store.rs:144-146 | present (native only) | | |

### SettingsDialog — Messages

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| System notifications on/off (default off) | SettingsDialog.svelte:768-777; settings.svelte.ts:118 | settings.rs:1366-1371; ui.rs:1909, 1929-1946; store.rs:114 | present | | |
| Browser permission asked on switching on; "denied" hint; disabled where there are none | SettingsDialog.svelte:171-178, 773, 778-780 | — | n/a | | |
| Show what the message says (default on), disabled while notifications are off | SettingsDialog.svelte:781-790 | settings.rs:1343-1357; ui.rs:1932-1936 | present | | |
| Also notify on reactions to my messages (default off), disabled while notifications are off | SettingsDialog.svelte:791-800; settings.svelte.ts:121 | — (no `notify_reactions`; `Frame::Reaction` only traced, ui.rs:1826-1834) | absent | Pref, checkbox (`settings.messages.reactions`) and the notification itself | M |
| Hint `settings.messages.countHint` | SettingsDialog.svelte:801 | settings.rs:1373 | present | | |
| Blink the taskbar icon: five switches (join, dm, poke, stream, leave; `settings.messages.blink*`) + hint | SettingsDialog.svelte:46-52, 803-812; settings.svelte.ts:64, 120, 187 | — (no urgency call in native or in Rune's API) | absent | Prefs, five checkboxes, and a way to ask the window for attention (Rune exposes none) | L |
| Strip location from photos before upload (default on) | SettingsDialog.svelte:813-819; settings.svelte.ts:131 | settings.rs:1375-1385; chat.rs:1251, 1295; net.rs:2563 | present | | |

### SettingsDialog — Look

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Language: system / English / Deutsch (default system), applies at once | SettingsDialog.svelte:822-830; i18n.svelte.ts:12-44 | settings.rs:1391-1406; ui/i18n.rs:13-52; store.rs:248 | present | "System" reads `LANGUAGE/LC_ALL/LC_MESSAGES/LANG` only (i18n.rs:37-52): on Windows these are usually unset, so system = English | M (Windows: ask the OS) |
| Theme: system (half dark, half light) + 9 themes, each as a small picture, chosen one ringed; default system; unknown id → system | SettingsDialog.svelte:30-40, 831-863; themes.ts:11-21; settings.svelte.ts:133, 191 | settings.rs:1407-1508, 1705-1720; theme.rs:84-97; store.rs:234-240 | present | Native adds Glass, Clear glass, Liquid metal | |
| Accent of one's own on/off, with tip; starts at the theme's own hue and strength (`accentNow`) | SettingsDialog.svelte:165-168, 864-876; themes.ts:73-78 | settings.rs:1561-1587 | partial | Starts at fixed hue 130 / chroma 0.06 whatever the theme, so switching it on changes the colour | S: add `pub fn accent_of(look: &Look, system_dark: bool) -> (f32, f32)` in theme.rs (from `palette(id).accent`, theme.rs:447-448) and use it at settings.rs:1579-1582 |
| Quick picks: red, orange, yellow, green, teal, blue, violet, pink (always shown, named, pressed state) | SettingsDialog.svelte:138-150, 877-890; themes.ts:33-42 | — | absent | Picks have chroma 0.12–0.2, above native's `MAX_CHROMA` 0.15 (theme.rs:52) | M (with the chroma range) |
| Preview of the accent as ground and as writing | SettingsDialog.svelte:892-895 | — | absent | | S: two samples in `look_tab` under `if own.is_some()` (text `settings.look.preview`, fills `th.accent`/`th.on_accent`) |
| Hue slider 0…359 step 1 with spectrum | SettingsDialog.svelte:897-912 | settings.rs:1510-1532 (24 dots, 15° apart) | partial | 24 fixed hues instead of a slider | S–M: `parts::slider` as for the hold (settings.rs:776-795) |
| Strength slider 0…0.3 step 0.005 with spectrum | SettingsDialog.svelte:913-928; themes.ts:30; client/public/theme.js:14 | settings.rs:1533-1551; theme.rs:52 (`MAX_CHROMA = 0.15`), store.rs:246 | partial | Five fixed strengths, at most 0.15 (half the web's range); a web accent stronger than 0.15 is clamped; theme.js also moves the lightness of a strong colour, which native does not | M |
| Hint `settings.look.accentHint` | SettingsDialog.svelte:930 | — | absent | | S: `parts::hint(t("settings.look.accentHint"), th)` after the strength field (settings.rs:1591) |
| Faces for people without a picture (default on) | SettingsDialog.svelte:932-935; settings.svelte.ts:111 | settings.rs:1593-1601; ui.rs:797, 1121 | present | | |
| Show less motion (default off) | SettingsDialog.svelte:936-939; settings.svelte.ts:112 | ui.rs:2592, 2632-2640 (follows the *system's* setting only) | absent | No pref, no checkbox; Rune has no switch to force reduced motion | M |
| Window ground / browser bar follow the theme | themes.ts:95-105 | ui.rs:1106-1116 (`set_window_backdrop`) | present | | |
| Stored accent cleaned (hue onto the circle, chroma into range, else none) | themes.ts:45-54; settings.svelte.ts:193 | store.rs:241-247 | present | Range differs (0.15) | |

### SettingsDialog — About

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Version and build (`settings.about.version`; in the app also the app's version) | SettingsDialog.svelte:943-953 | settings.rs:1604-1618, 1623-1636 | present | | |
| Free software line with link to the source (`settings.about.source`) | SettingsDialog.svelte:954-958; vite.config.ts:47 | — | absent | | S: in `about_tab` split `t("settings.about.source")` at `<source>`/`</source>` as `offer_view` does for `<link>` (ui.rs:2980-2981) and open `https://github.com/hjiaky/schatter` with `tx.open_url` (as ui.rs:3014) |
| "What changed": changelog, newest first, running version open and marked, others folded | SettingsDialog.svelte:960-964; Changelog.svelte:1-49; changelog.ts | — | in work (absent) | see Changelog section | M |
| Update the app: loading / loaded + Restart / offer + Update or download link, with hint naming the server | SettingsDialog.svelte:965-988 | ui.rs:2961-3035 (`offer_view`: a notice in the sidebar with a link to the browser, `sidebar.app.desktopNotice`); offer.rs | in work (partial) | Nothing in the settings; no download inside the program, no restart; size and SHA-256 of the offer (offer.rs:17-18) are never shown | M |
| "Get the desktop app" (download link, size, SHA-256) | SettingsDialog.svelte:989-1003 | — | n/a | Shown in a browser only | |

### settings.svelte.ts — what is kept (settings not on a page)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Settings kept on the device, unknown values brought into range on load | settings.svelte.ts:165-198 | store.rs:98-305 (`Prefs::sane`), 596-611 | present | | |
| Member list folded | settings.svelte.ts:51, 170 | store.rs:151; chat.rs:1450; ui.rs:2610 | present | | |
| Server banner folded | settings.svelte.ts:53 | store.rs:112; sidebar.rs:107-125 | present | | |
| Direct messages folded / archive folded (default open / folded) | settings.svelte.ts:55-56, 172 | — (no such pref; sidebar slice) | absent | Folds not kept (verify in the sidebar inventory whether the lists fold at all) | S–M |
| Soundboard volume 0…1 (default 0.6) | settings.svelte.ts:58, 117 | store.rs:113, 252; soundboard.rs:64-101 | present | Native steps 0.1…1.0 | |
| Per-person voice volume 0…2 | settings.svelte.ts:70, 208-211 | store.rs:123, 253-261 | present | | |
| Per-person screen-sound volume 0…2 | settings.svelte.ts:86, 213-216 | store.rs:124; screens.rs:167-216 | present | | |
| Newest app version noticed per server | settings.svelte.ts:90, 181-186 | store.rs:121, 262-266; ui.rs:3030-3036 | present | | |
| Programs whose sound a share carries (≤64) | settings.svelte.ts:84, 188-189 | store.rs:149, 225-226, 289-300 (≤32) | present | | |
| Migrations of older stored keys (`schatter.members`, `dmFolded`, `screenGameFps`) | settings.svelte.ts:168-177 | — | n/a (migration from Electron is in work) | | |
| `keyLabel`: names for Space, Ctrl, Shift, Alt, Caps Lock | settings.svelte.ts:235-252 | settings.rs:64-96 (`key_name`, raw) | partial | see PTT row | S |

### i18n.svelte.ts / identity.ts / look.ts / colour.ts / zoom.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Words in English and German, English as fallback, `{name}` filled in | i18n.svelte.ts:12-58 | i18n.rs:13-126; native/build.rs | present | | |
| Plurals (`_one`/`_other` by `Intl.PluralRules`) | i18n.svelte.ts:60-76 | i18n.rs:92-98 | present | English/German rule only | |
| Marked parts of a text (`<tag>…</tag>`) | i18n.svelte.ts:78-98 | i18n.rs:133-; settings.rs:1623-1636 | present | | |
| Numbers and dates as the language writes them | i18n.svelte.ts:100-113 | settings.rs:701-705, 1272-1280; ui/time.rs | partial | Decimal comma done by hand in two places; count in `tn` not grouped | S |
| Identity made on first start, kept, signed with | identity.ts:26-30, 41-81 | core/src/identity.rs:61-109; store.rs:410-424; main.rs:138-141 | present | | |
| Stored identity that cannot be read is set aside, a new one made, and the person told (confirm dialog `core.identity.setAsideTitle`) | identity.ts:32-73; app.svelte.ts:214-223 | store.rs:410-420; main.rs:138-148 | partial | Native never overwrites it either, but refuses to start and prints the reason to stderr: no window, no dialog | M |
| `lookOf`/`cardLook`/`factsOf`: a worn item's picture | look.ts:16-32 | — | in work (absent) | cases/collection/skins | M–L |
| `cardCut`/`fitsCard`: shape of a card picture | look.ts:34-68 | — | absent | with the card picture row | M |
| `cssColour`: only `#rrggbb` from a server is drawn | colour.ts:74-79 | dialogs.rs:1988 (`chosen(..)` parses the colour) | present | | |
| Picture viewer zoom: wheel, pinch, buttons/keys (×1.25), up to 8×, pan, double click | zoom.ts:1-102 | dialogs.rs:2917-2946 (`picture_view`: fitted to 860×620, nothing else) | absent | No zoom or pan in the picture dialog (not the app-wide zoom that is in work) | M |

### Dialogs.svelte — add server

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Field (placeholder `chat.example.org`, focused), Add disabled while empty, Enter submits | Dialogs.svelte:61-65, 172-193 | dialogs.rs:53-67, 1278-1312 | present | | |
| Bare host → https (http for localhost/127./10./192.168./[::1]); invite or claim after `#` | lib/address.ts:74-; app.svelte.ts:677-693 | dialogs.rs:375-409 | present | Code not percent-decoded (noted in code) | |
| Error `core.add.notAddress` under the field | app.svelte.ts:679; Dialogs.svelte:188 | dialogs.rs:457-463, 1299 | present | | |
| Plain http refused outside this computer/own network (`core.add.httpsOnlyApp`) | app.svelte.ts:680-681; address.ts:67-72 | — | in work (absent) | | S–M |
| Known server: only gone to; invite handed on if not yet in | app.svelte.ts:682-685 | dialogs.rs:464-478 | present | | |

### Dialogs.svelte — invite

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: mods and up, or members where the owner allows and one is not timed out (`canInvite`) | Sidebar.svelte:219-224; server.svelte.ts:701-705 | sidebar.rs:764-770; ui.rs:316-321 | present | built with this inventory | |
| No link is made by opening or by changing options: "Create link" button makes it (`act invite_create`); a link made earlier in the session for the same options is shown again (`madeInvite`) | Dialogs.svelte:28-31, 45-51, 144-158, 214-221; server.svelte.ts:3233-3257 | dialogs.rs:533-558, 1356-1378 | present | built with this inventory: a link is made by "Create link" only; other terms let go of the link there is | |
| Link field read-only, mono, selected on focus; placeholder "No link"/"Creating a link" | Dialogs.svelte:204-212 | dialogs.rs:1386-1408 | partial | "No link" is shown now (built with this inventory); the text cannot be selected | |
| Copy link, button turns to "Copied" | Dialogs.svelte:165-167, 220 | dialogs.rs:1409-1417 (`tx.copy`, notice) | present | | |
| Refusal shown under the field (`inviteError`, e.g. rate limit); button disabled while creating or offline | Dialogs.svelte:160-163, 196-197, 217, 223-225 | ui.rs:1844-1892 (error → passing notice); dialog stays on "Creating a link" for ever | partial | a refused link can be asked for again (built with this inventory); the refusal is a passing notice, not a line in the dialog | |
| Expires: 1 hour / 1 day / 7 days (default) / never | Dialogs.svelte:26, 228-236 | dialogs.rs:537, 1348-1364 | present | Segmented control instead of select | |
| Uses: any (default) / once / ten | Dialogs.svelte:27, 237-244 | dialogs.rs:1365-1380 | present | | |
| Lead names the server | Dialogs.svelte:202 | dialogs.rs:1385 | present | | |
| Link form `<server>/#invite=<code>` | server.svelte.ts `inviteLink` | dialogs.rs:1347 | present | | |

### Dialogs.svelte — create channel

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: admin/owner | Sidebar.svelte:269-282, 358, 416 | sidebar.rs:820-841 (`can_manage`) | present | | |
| Kind text/voice (preset by where it was opened) | Dialogs.svelte:44, 251-258 | dialogs.rs:104-116, 1426-1443 | present | | |
| Name field focused, max = `limits.channel_name`, Enter submits; `act channel_create` | Dialogs.svelte:81-88, 259-269; server.svelte.ts:3212 | dialogs.rs:560-579, 1444-1459 (cap 48 fixed) | partial | Fixed 48 instead of `st.server.limits.channel_name` (wire.rs:521) | S |
| Name problem shown, Create disabled while empty or invalid | Dialogs.svelte:79, 270-274 | dialogs.rs:1461-1464 (always enabled; empty does nothing) | absent | see name validation (Profile) | M (shared) |

### Dialogs.svelte — server settings

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: owner only | Sidebar.svelte:287-292 | sidebar.rs:842-857 | present | | |
| Server picture: preview, Choose (PNG/JPEG/GIF, shape kept), Remove (only when there is one), error under it; feature `avatar`; `set_icon` | Dialogs.svelte:99-112, 280-306 | dialogs.rs:2432-2459; settings.rs:177-205 (`Request::SetIcon`) | partial | No preview; Remove always shown; error as notice | S: show Remove only when the server has an icon (as the rail knows it); preview M |
| Name field (focused, max `limits.server_name`), Save disabled when empty/invalid, closes the dialog; `act server_update {name}` | Dialogs.svelte:90-97, 307-325 | dialogs.rs:2460-2496 (cap 32 fixed) | partial | Dialog stays open with no sign that it was saved; Enter does not save (no `on_submit`); no validation | S: `.on_submit` on the field and `s.close(tx)` after the `act` |
| Tables for games on/off + note; admins/owner where `table_switch`; `act tables {on}` | Dialogs.svelte:326-342; server.svelte.ts:3327-3334 | dialogs.rs:2497-2521 | present | | |
| Cases on/off + note; owner where `cases_switch`; `act cases {on}` | Dialogs.svelte:343-360; server.svelte.ts:1556-1620 | — | in work (absent) | | M |
| Give cases (`GiftCases`), also as its own dialog from a person's menu (`gift-cases`) | Dialogs.svelte:361-364, 396-399 | — | in work (absent) | | M |
| Collection dialog | Dialogs.svelte:394-395 | — | in work (absent) | | L |
| Soundboard slots for members / moderators / admins, 0…64 each; feature `sound`; `sound_slots` | Dialogs.svelte:128-133, 366-389 | dialogs.rs:440-442, 2522-2578 | present | −/+ steppers instead of number fields | |
| Note under the slots (`dialogs.sound.note`) | Dialogs.svelte:390 | — | absent | | S: `.child(parts::hint(t("dialogs.sound.note"), th))` after dialogs.rs:2555 |

### Dialogs.svelte — groups

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: admin/owner and feature `acl` | Sidebar.svelte:239-244 | sidebar.rs:782-793 | present | | |
| List: colour, name, member count, Delete (`act group_delete`, no question); "no groups" hint; lead | Dialogs.svelte:404-420 | dialogs.rs:1971-2007, 2014 | present | Trash icon instead of a "Delete" button | |
| New group: colour (free picker, default `#5b8c5a`), name (max `limits.name`), Create; Enter submits; `act group_create` | Dialogs.svelte:126, 135-142, 421-434 | dialogs.rs:208-210, 2008-2064 | partial | Colour is one of eight, cycled by pressing; Enter does not create (no `on_submit`); button says `common.add` (web `common.create`); no name check | S: `.on_submit(...)` on `boxed` (dialogs.rs:2036-2046) calling the same closure; label `common.create`. Free colour picker M |
| "Access defaults" button → channel settings for all channels | Dialogs.svelte:436-440 | dialogs.rs:2065-2076 | present | | |

### Dialogs.svelte — notifications (per server)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: feature `read` | Sidebar.svelte:249-254 | sidebar.rs:794-807 | present | | |
| Server level: all / mentions (default) / none; `notify_set` | Dialogs.svelte:450-465 | dialogs.rs:1474-1518, 1556-1560 | present | | |
| "Let people write to me directly" (feature `dm`); `dm_policy` | Dialogs.svelte:466-479 | dialogs.rs:1561-1574 | present | | |
| Per channel: same as server / all / mentions / none | Dialogs.svelte:480-497 | dialogs.rs:1481-1547 | partial | Voice channels that are written in (feature `voice_text`, label `dialogs.notify.voiceChannel`) are not listed: native knows no `voice_text` anywhere | S: chain `st.channels_of(ChannelKind::Voice)` when `s.has("voice_text")` at dialogs.rs:1485 |

### Dialogs.svelte — moderate (timeout / kick / ban one person)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Titles, leads, action button per kind | Dialogs.svelte:506-526, 576-582 | dialogs.rs:1580-1600, 1684 | present | | |
| Ban: "came with an invite (of X)" (`member_info`) | Dialogs.svelte:56, 527-533 | dialogs.rs:146-151, 898-915, 1601-1603 | present | | |
| Timeout for: 10 min / 1 h (default) / 1 day / 7 days / 4 weeks; `act timeout {until, reason}` | Dialogs.svelte:53, 534-546, 120 | dialogs.rs:158-161, 1605-1611, 1693-1697 | present | | |
| Ban for: until lifted (default) / 1 h / 1 day / 7 days | Dialogs.svelte:53, 538-542 | dialogs.rs:1612-1617 | present | | |
| Ban: delete their messages of nothing / hour / day / week / all | Dialogs.svelte:547-557 | dialogs.rs:1634-1653 | present | | |
| Ban: block the address too | Dialogs.svelte:558-561 | dialogs.rs:1654-1666 | present | | |
| Reason (focused, max `limits.reason`); Enter submits | Dialogs.svelte:563-573 | dialogs.rs:1668-1682 (cap 200) | partial | Enter does nothing (no `on_submit`) | S: move the closure of `dlg-moderate-go` into a `fn moderate_go(&mut self, tx)` and use it for `.on_submit` too |
| Cancel button | Dialogs.svelte:575 | — | absent | Only the x and Escape | S: `parts::btn("dlg-moderate-cancel", t("common.cancel"), Kind::Quiet, th).on_press_tx(|s, tx| s.close(tx))` before the action at dialogs.rs:1683 |
| Frames: `act kick`, `act ban {until, reason, purge, block_addr}` | Dialogs.svelte:114-124 | dialogs.rs:1689-1712 | present | | |

### Dialogs.svelte — confirm

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Title, body, Cancel, action (danger or primary) | Dialogs.svelte:586-608 | dialogs.rs:89-95, 1314-1342 | present | | |
| The action button has the focus, so Enter confirms | Dialogs.svelte:597 (`use:autofocus`) | dialogs.rs:1328-1340 (no autofocus: the first Tab stop gets the focus) | partial | Enter does not confirm (lands on close/cancel) | S: `.autofocus()` on `dlg-confirm-go` (Rune `El::autofocus`, focus.rs:487) |
| Delete channel (text / voice / voice that is written in: three bodies) | Sidebar.svelte:80-96 | sidebar.rs:380-407; dialogs.rs:504-510 | partial | No `sidebar.confirm.deleteVoiceTextBody` (no `voice_text`) | S |
| Delete message (own / someone else's) | Chat.svelte:675-684 | chat.rs:2869; dialogs.rs:511-521 | present | (chat slice) | |
| Leave server (`act leave`; not the owner; feature `act`) | Sidebar.svelte:98-109; server.svelte.ts:3487-3494 | sidebar.rs:870-886; dialogs.rs:522-524 | present | | |
| Remove server from the list | app.svelte.ts:698-707 | sidebar.rs:888-902; dialogs.rs:525 | present | | |
| Delete file | (FileBrowser) | dialogs.rs:526-528 | present | (files slice) | |
| Identity set aside notice | app.svelte.ts:214-223 | — | partial | see identity row | M |

### ChannelSettings.svelte (one channel, or the access defaults)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: admin/owner (and `acl` for the lists) | Sidebar.svelte:395, 465 | sidebar.rs:282-294 | present | | |
| Title: channel name, or "Access defaults" | ChannelSettings.svelte:97 | dialogs.rs:2088-2091 | present | | |
| Name (max `limits.channel_name`) with problem line, Save disabled when invalid | ChannelSettings.svelte:77-82, 100-109, 121 | dialogs.rs:2134-2148 (cap 48) | partial | No validation, fixed length | M (shared) |
| Topic (max `limits.topic`) | ChannelSettings.svelte:110-113 | dialogs.rs:2149-2163 (cap 200) | present | | |
| Save sends only what changed (`act channel_update {name?, topic?}`); nothing if nothing changed | ChannelSettings.svelte:84-92 | dialogs.rs:2168-2184 | partial | Always sends name and topic, changed or not: an audit entry and a broadcast for nothing; no sign that it was saved; Enter does not save | S: compare with `state.channel(&c)` and send only the fields that differ, none if none |
| Move up / down (`act channel_update {position}`, one action) | ChannelSettings.svelte:115-120; server.svelte.ts:3440-3446 | dialogs.rs:2186-2200, 2372-2421 | partial | Works, but with two actions (two audit entries) where the web sends one | S–M |
| Lists heading and hint | ChannelSettings.svelte:126-129 | dialogs.rs:2203-2210 | present | | |
| Permissions listed: view, send, react, mention everyone, **manage messages**, attach (text); view, speak, share (voice); a voice channel that is written in gets the text ones too; the defaults dialog shows all eight | ChannelSettings.svelte:11-20, 50-52 | dialogs.rs:2092-2105 | partial | `manage_messages` is missing altogether; the access defaults show only the five text ones (no manage messages, speak, share); voice-with-chat gets no text permissions | S: build the list from one table of (perm, key, kinds, everyone) as the web has, all of it when `defaults`, plus text ones for voice when `has("voice_text")`; key `dialogs.perm.manageMessages` exists |
| Summary per permission: the names; else "Server default: …" from the defaults' list; else "Everyone" / "Moderators and up" (mention everyone, manage messages) | ChannelSettings.svelte:54-61 | dialogs.rs:2214-2228 | partial | No "Server default: …" (the list for `''` is never asked for); only `mention_everyone` falls back to mods | S: second `Request::AclGet { channel: "" }` in `ChannelSettings::new`, keep it as `defaults`, accept it in `dialog_frame` (dialogs.rs:847), use `dialogs.acl.serverDefault` |
| Subject names: person, group ("a deleted group"), role subjects `r:member/mod/admin/owner` as "Everyone / Moderators and up / Admins / The owner" | server.svelte.ts:3472-3484 | dialogs.rs:2106-2122 | partial | Only `r:mod` is named; `r:admin`, `r:owner`, `r:member` are shown raw | S: map them to `core.acl.everyone/modsUp/admins/owner` in `subject_name` |
| Change → picker: moderators and up, every group, every member by name (checkboxes) | ChannelSettings.svelte:63-70, 136-162 | dialogs.rs:2241-2298 (≤64 groups, ≤200 members) | present | | |
| Picker buttons: Cancel, Use default (`act acl_set {subjects: null}`), Only these (disabled while none is chosen) | ChannelSettings.svelte:72-75, 163-169 | dialogs.rs:2299-2364 | partial | "Only these" with nothing chosen sends `subjects: Some([])` (web: disabled, and an empty list is sent as null) | S: at dialogs.rs:2341 return (or send `None`) when `chosen.is_empty()`, and draw the button disabled |
| Lists loaded on open (`acl_get`), again after a change | ChannelSettings.svelte:42-44 | dialogs.rs:240-245, 847-865 | present | | |

### Moderation.svelte (bans, invites, audit log)

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| Gate: mods and up with feature `mod` | Sidebar.svelte:259-264; server.svelte.ts:697-699 | sidebar.rs:808-819; ui.rs:305-307 | present | | |
| Three tabs; each loads on showing (`bans_get`, `invite_list`, `audit_get`) | Moderation.svelte:11-25, 214-228 | dialogs.rs:185-199, 1727-1758 | present | | |
| Bans: name (or first 8 of the id), "by X, until D / until lifted[: reason]" | Moderation.svelte:27-35, 232-237 | dialogs.rs:1767-1808 | present | | |
| Lift a ban (`act unban`, list reloaded) | Moderation.svelte:238; server.svelte.ts:3305-3306 | dialogs.rs:1809-1819, 836-846 | present | | |
| "No bans" and the note under the list | Moderation.svelte:240-245 | dialogs.rs:1769-1771, 1822 | present | | |
| Invites: owner's switch "members may create invites" (`act server_update {invites_by}`) | Moderation.svelte:247-256; server.svelte.ts:3323 | dialogs.rs:1825-1847 | present | | |
| Invites: code, "by X, used n [of m], expires D / expired / never" | Moderation.svelte:37-48, 257-262 | dialogs.rs:1848-1894 | present | | |
| Revoke an invite (`act invite_revoke`, list reloaded) | Moderation.svelte:263-265; server.svelte.ts:3318-3319 | dialogs.rs:1895-1909 | present | | |
| "No invites" | Moderation.svelte:267-269 | dialogs.rs:1849-1851 | present | | |
| Copy an invite's code or link from the list | — | — | (neither) | | |
| Audit: actor, sentence, time, signed / signature does not fit / not signed | Moderation.svelte:271-284 | dialogs.rs:1913-1933, 3093-3099 | present | Unsigned is said more sharply (`native.audit.serverWord`, as a warning) | |
| Audit: "Older" loads the next page (`audit_get {before}`); "empty" | Moderation.svelte:285-290 | dialogs.rs:1914-1916, 1934-1955, 820-835 | present | | |
| Audit sentence — leave, timeout (+ended, +reason), kick, ban (+purge, +reason), unban, voice mute/unmute, voice kick, invite create/revoke, channel create (text/voice/other), channel delete, server rename, file move, file delete, message delete | Moderation.svelte:87-123, 178-205 | dialogs.rs:3124-3198 | in work (present) | `ban` with `purge: 0/false` reads as a purge (`is_some()` vs truthy) | S |
| Audit sentence — role given (`roleOwner/Admin/Mod/Regular/Member/roleOther`) | Moderation.svelte:53-59, 89-92 | dialogs.rs:3126-3129 uses key `dialogs.audit.role`, which does not exist | in work (broken) | The line shows the raw key `dialogs.audit.role` | S: match `s("role")` to `dialogs.audit.roleOwner/roleAdmin/roleMod/roleRegular/roleMember`, else `roleOther`, with `name` |
| Audit sentence — who may invite (`invitesByMember`/`invitesByMod`/`serverChange`) | Moderation.svelte:178-182 | dialogs.rs:3180-3183 uses key `dialogs.audit.invitesBy`, which does not exist | in work (broken) | The line shows the raw key | S: `"member"` → `dialogs.audit.invitesByMember`, `"mod"` → `invitesByMod`, else `dialogs.audit.serverChange` |
| Audit sentence — channel update (rename, rename+topic, topic, move, other) | Moderation.svelte:124-140 | — (falls to `other => cut(other, 32)`) | in work (absent) | Shows the bare word `channel_update` | S–M |
| Audit sentence — acl_set (defaults / channel / gone / back to default) | Moderation.svelte:141-155 | — | in work (absent) | Shows `acl_set` | M |
| Audit sentence — group create / update / delete / member added or removed | Moderation.svelte:156-177 | — | in work (absent) | Shows `group_*` | S–M |
| Audit sentence — tables on/off, cases (on/off/group), case gift | Moderation.svelte:183-194 | — | in work (absent) | Shows `tables` / `cases` / `case_gift` | S |
| Audit: what is not understood is said in words (`dialogs.audit.unknown`), never shown as it came | Moderation.svelte:61-74, 206-209 | dialogs.rs:3102-3104 (empty line for non-JSON), 3199 (`other => cut(other, 32)`: the server's own string is drawn) | in work (partial) | A hostile or newer server's `k` is shown as written, up to 32 characters | S: both fall-throughs return `t("dialogs.audit.unknown")` |
| Audit filters | — | — | (neither) | | |

### Changelog.svelte / changelog.ts

| Feature | Electron (file:line) | Native (file:line) | Status | What is missing | Size |
|---|---|---|---|---|---|
| `CHANGELOG.md` bundled at build time and parsed into versions, groups, notes, items (≤200 releases, ≤20 000 lines) | changelog.ts:35-106; Changelog.svelte:5, 13 | — | in work (absent) | Port `parse_changelog` (pure function, ~70 lines) over `include_str!("../../../CHANGELOG.md")` | M |
| Versions newest first, each folded; the running one open and marked "This version"; "Not released yet" | Changelog.svelte:16, 26-34; changelog.ts:108-113 | — | in work (absent) | Fold state per release in `SettingsDialog`, match `CARGO_PKG_VERSION` | M |
| Items and notes drawn as text with the inline marks of messages (bold, italic, code, links), never as HTML | Changelog.svelte:19-24, 36-44 | (ui/markup.rs and ui/rich.rs could draw it) | in work (absent) | | M |
