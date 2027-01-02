# Patch notes

The version number belongs to the desktop app. The web client is served by
the server and gets the same changes as soon as the server is updated.

## Unreleased

**Voice**
- "When I speak" lets in less of the people in the next room. Your microphone
  was turned up before Schatter looked at how loud a sound is, so a voice
  from the kitchen was as loud as yours, and the slider did next to nothing.
  Now the sound is judged as it comes in, and turned up only afterwards. In
  the browser, the app and on Android.
- It learns how loud you are and leaves out what is much quieter, also
  smacking and eating, as far as it can be told from speaking. In the
  browser, the app, the Rust client and on Android.
- What it cannot do: tell who is speaking. A neighbour as loud as you is
  heard. A much quieter one who talks on while you say nothing is heard after
  a few seconds, until you speak: it could be you, leaning back. And if two
  of you share one microphone, the one far away from it may be cut after the
  near one.
- If you had raised "Open the microphone above" in the browser or the app, it
  is back at -45 dB: the scale is that of your microphone now. If your
  microphone is very quiet, others may miss the first seconds of a call, or
  much of what you say: lower the slider until the bar passes it.
- Noise suppression and the automatic microphone level, switched during a
  call, take effect at once. In the browser and the app they did nothing
  until the next call.

**Cameras**
- You can turn your camera on in a voice channel, also while you share your
  screen. You see the picture first, and nobody else does until you say so.
  While it is on, everyone in the channel sees a still picture of you,
  renewed every half minute; whoever clicks it sees you live. The settings
  have the camera, its resolution and its frame rate. In the browser, the
  app and the Rust client; on Android you can watch the others. The server
  has to be updated first.
- With the window in the tray, the tray's icon says that your camera is on or
  your screen is shared, in the app and the Rust client. A camera that only
  you look at stops when the window goes out of sight.
- You can watch up to nine screens and cameras at once.
- In the Rust client the buttons over narrow screens, such as phones shared
  beside each other, are no longer cut off or over each other.

**Cases**
- Cases are off on a new server. Opening one is a game of chance, so only
  an owner who goes looking for it switches them on, in the server's
  settings. A server whose owner never touched the switch has them off
  after the update too; what people hold and wear stays.

**Collection**
- Ten items of one tier can be fused into one of the next: grey into green,
  up to purple into gold. In the collection, "Fuse…" puts a crucible where
  the case stands; you pick what you give up or let it fill itself with the
  oldest, and see what tier will come of it before you do it. What went in
  is gone for good, so the item on your card cannot be picked. In the
  browser, the app, the Rust client and on Android; the server has to be
  updated first.
- The collection is larger where the window has room for it, with up to six
  items in a row. In the browser, the app and the Rust client.
- Picking an item near the end of a long collection no longer moves the
  items: what you picked is shown beside them, wherever you are. In the Rust
  client it was out of sight there.
- In a narrow window of the Rust client the filters no longer cover the
  title of the collection, and the keyboard shows which item it is on.

**People**
- You can save someone as a contact, in their menu (right click, or the three
  dots on their card). Their card then has a check beside the name, on every
  server you meet them on, and says so when they have another name than when
  you saved them. Only you see it: it stays on this device and no server is
  told. It goes by the person's key, so another member who takes their name or
  picture does not get it. It does not prove that they are there: who is a
  member and who is online is what the server says. In the browser, the app,
  the Rust client and on Android.

**Watching on a slow connection**
- Screens and cameras are sent in more than one size, and you get the one
  your window has use for. If your connection cannot keep up, your picture
  becomes smaller instead of freezing, says so, and grows again by itself;
  nobody else's changes. At the picture you can choose "Always large" or
  "Always small"; should only the large one come, since the connection of
  who sends it carries no more, the picture says so. In the browser, the
  app, the Rust client and on Android; the server has to be updated first.
- Where the server was asked for too much at once, a picture could stay small
  for good and its sender be blamed for it. It is asked for again now. In the
  browser, the app, the Rust client and on Android.
- In the browser and the app, a line that loses packets every other second no
  longer gets the large picture back every ten seconds.
- A viewer's connection can no longer be flooded by somebody who sends their
  picture in two ways at once. The server has to be updated.
- A screen shared from a browser or the app after a camera, or after another
  screen, no longer sometimes stays blurred or nearly still. The server has
  to be updated.
- In the Rust client the small picture of your own screen no longer sometimes
  stays in the voice panel after you stopped sharing.

**Files**
- Files can be sent for a time only: an hour, a day or a week, chosen above
  the message box once a file is attached. After that the server deletes
  them, and the message says that they expired. Whoever opened a file
  before may have kept it. In the browser, the app, the Rust client and on
  Android; the server has to be updated first.
- A photo sent without where it was taken now also loses what a phone puts
  behind it: a film of the moment or further pictures, which say it again. In
  the browser, the app and the Rust client; Android did so already.
- For the server's operator: a file counts as 16 kB at least against the day,
  a member's share and the quota, so a server with very many small ones shows
  more in use than before.

**Safety**
- What is deleted is overwritten in the server's database, not only hidden. In
  the journal beside it (`schatter.db-wal`) it can stay a while longer.
  Text deleted before the update may still be in the file: stop the server and
  run `VACUUM` on it once.
- A ban that also refuses the network address no longer locks out members at
  that address, and lifting the ban lifts that too.
- One member can no longer slow the server down for everyone with very many
  tiny files, or keep others' ephemeral messages from being shown.
- A server's sound is played only if it is the one the server lists, so that
  no server decides what another's button plays. In the browser and the app.
- A microphone test stopped while the browser still asked for the microphone
  no longer begins. In the browser and the app.

**Connection**
- A server whose name has several addresses is reached if one of them
  answers. Before, broken IPv6 kept the Rust client and Android out.
- In the browser, a server added in one tab no longer vanishes when another
  tab hears from its servers.
- An edit the connection broke off under comes back into the message box. In
  the browser and the app.
- A server that was away for longer than a minute and a half, for an
  update say, comes back by itself: it is tried every few minutes, and at
  once when you look at the window. Before, the app stayed offline until
  you pressed "Try again". In the browser, the app, the Rust client and on
  Android.
- A message that was on its way when the connection broke no longer vanishes
  as it comes back, in the browser and the app: it stays with its text, to be
  sent again or discarded, also in a conversation that has no other message.
  One that did arrive is not offered again, in the Rust client neither.

- Going to another channel while someone there turned a camera or a screen on
  could end the call that was just being made. In the browser, the app, the
  Rust client and on Android.
- A call is joined again by itself only if the connection was gone for less
  than two minutes. Before, a laptop closed in a call could be back in the
  channel the next day, with the microphone on. And a device that comes back
  no longer throws you out of the call you went on with on another. Schatter
  says so in both cases. In the browser, the app, the Rust client and on
  Android; the server has to be updated for the second.
- Changing channels quickly could end the new call with what the server still
  had to say of the old one. In the browser, the app, the Rust client and on
  Android; the server has to be updated first.

**Invites**
- The dialog that makes an invite lists the open ones you made, each with
  a button to revoke it. A link you revoked is not offered again.

**Direct messages**
- Direct messages are end-to-end encrypted: only you and the other person
  can read them, not whoever runs the server. It happens by itself as soon
  as both of you have this version and the server does too, and then stays
  that way. The head of the conversation says whether it is on; a click on
  it shows the other person's key to compare. Ephemeral messages between
  two people are encrypted as well, with their files. In the browser, the
  app, the Rust client and on Android.
- What it does not do: the server still sees who writes to whom and when.
  Whoever gets hold of your identity can read old messages too, so take
  care of it. Older messages stay as they were and are marked "not
  encrypted". On a device with an older Schatter, encrypted messages show
  up as gibberish: update it.
- Going back to a server no longer marks a direct message there as read that
  you have not seen, nor does a channel hidden behind the direct messages. In
  the browser and the app; for ephemeral messages in the Rust client too.
- In the Rust client, what you type after opening another conversation from
  the bell goes into that one. Now and then it went to the bell instead.
- One conversation can be muted, from the menu of the person it is with.
  Its messages are still counted.

**Push to talk**
- A key that writes no longer opens the microphone while you write in a
  text field. A key like F8 still talks there too.
- The key can also work while another program is in front, a game for
  instance. It is off until you switch it on, under Voice at push to talk.
  Schatter only looks whether this one key is held, only in a call, and the
  game still gets the key. Under Wayland your desktop has to pass the key
  on; the settings say so where it cannot, and which key it took. In the desktop app and the Rust
  client; a browser cannot do it.

**Your identity**
- Where the identity you chose for a server cannot be opened, nobody goes there,
  and it says why. Before, your first identity went in its place, and the server
  learned whose both are. In the Rust client and on Android.
- The file you export can have a password on it, and does unless you choose
  otherwise. Without the password nobody can open it, you included: there is
  no way back from a forgotten one. Files without a password still work. In
  the browser, the app, the Rust client and on Android; a Schatter from
  before this cannot open a file with a password.
- The app and the Rust client seal your key with your system's keyring, on
  Windows with your login. What lies on the disk is then of no use without
  it. It happens by itself: on Linux once your computer was restarted, on
  Windows at the second start of Schatter. Under Profile you see whether it
  did. If the keyring is locked or gone nothing is lost: Schatter says so,
  tries again, and takes an exported file. So keep one.
- Nobody has to enter a password for that. Schatter seals by itself only
  where your keyring opens without one. If it wants one later, Schatter
  offers to switch the sealing off, and so do the settings under Profile.
  Your key then lies on the disk as it is. On KDE the app seals
  only when you ask it to, since KWallet may want a password.
- Moving from the app to the Rust client now takes that exported file, since
  only the app can open the key it sealed. Your servers come along.

**Members**
- A person's card no longer has their whole key at its foot. A small button
  beside the short one copies the whole key. In the browser, the app and the
  Rust client.
- Where two people have the same name, the start of their key stands under
  the name and no longer takes its place.

**Bots**
- An admin can mark a member as a bot, in the menu of a person. A bot is
  always shown as a robot, with square eyes and an antenna, and has no
  picture of its own.
- A bot can put commands under its messages, as buttons that look like the
  line of formats. A press sends exactly what is on the button as your own
  message, for everyone in the channel to see.
- Type `/` to see the commands of the bots in a channel.
- All of this is in the Rust client too.

**Channels**
- The names of channels have the whole width of the list: the buttons beside
  them are gone. Files, settings, delete and the messages of a voice channel
  are in the menu of a channel, on a right click or with a finger held on
  it. A voice channel says on its row what is unread in it. In the browser,
  the app and the Rust client.

**Chat**
- Ctrl+C copies the text you selected, also when it is all of a message.
  The name and the time are only added where more than one message is
  selected. In the Rust client too.
- Photos in ephemeral messages lose their location data before they are
  sent, as uploads do: until now they kept it, whatever the setting said.
  In the Rust client too.
- "Copy text" and "Select all" stand first in the menu of a message, in
  both clients.
- FLAC and AAC files, and MP3 files without tags, now have a play button
  when they were sent from the Rust client, and an M4A plays as a sound,
  not as a black film. A sound or film sent without its type is played by
  the ending of its name, also in messages already sent. In both clients.
- A sound or film in an ephemeral message plays there too, with the
  download beside the player, and stops when the message goes. In both
  clients.

**Screens**
- A screen you watch can be taken out into a window of its own, made as
  large or small as you like: the button with the arrow on it. That works
  for each screen you watch, and it is then gone from the app. Close the
  window and it is back. In the browser, the app and the Rust client.

**Tones**
- New tones, easier to tell from each other. Someone shares their screen: a
  short note twice and a higher one after it. A poke: a small bell, struck
  twice. Your microphone off and on: two dry knocks. Your headphones off and
  on: one long glide. Someone comes or goes: as before. In the browser, the
  app, the Rust client and on Android.

**Rust client**
- On Linux a sound system that does not answer no longer stops calls and
  connections when a screen is shared with its sound.
- Whoever watches your screen sees it as it is now. A share of more than
  some six megabits a second fell further and further behind, after some
  minutes by a minute. What the connection does not carry is left out, not
  shown later.
- Changing the identity for a server takes hold at once: nothing of the
  one before stays in the window (who is in the voice channel, what you
  may do, conversations), and a call it was in ends.
- Import a file and every other button that asks for a file say so when
  the system's file window cannot be opened, and that it is on its way
  when it takes long.
- "Ask me which screen again" asks at once while you are sharing, and
  otherwise says that it will the next time.
- The pictures of a large collection no longer flicker while a case is
  opened.

## 0.1.14 (2026-12-23)

**Rust client**
- The Rust client is there to be downloaded: a program of its own, with no
  browser inside. It has cases, the collection and the pictures behind
  cards, which look the same as in the browser, the bell, archived
  conversations, a viewer for pictures, films and sounds in the chat, and
  notifications and a tray icon on Windows and Linux. On its first start
  it takes over your identity, servers and settings from the app with the
  web client. It is new: on Windows only machines have tried it so far.

**Guests**
- Guest mode: whoever joins sees only the channels opened to guests, and
  there only what was written since they joined. Guests can write, talk
  and watch, but not upload files or pictures, share a screen, play, make
  invites or start conversations. Everything opens once a moderator makes
  them a member.
- A lobby: a voice channel with a chat, open to guests. A new server has
  one, and guest mode on.
- On a server you already have, guest mode is off until the owner switches
  it on in the server settings. The switch offers to make everyone who is
  there a member; without that, people who were never made one become
  guests.
- Channel settings say who sees a channel: everyone with guests, members
  and up, moderators and up, or certain people and groups.

**Files**
- Admins and the owner see the files of all channels in one list: "All
  channels" at the top of the file browser, sorted by date, size, name,
  person or channel, with a field to filter by name.

**Two apps to choose from**
- In the browser, the settings offer two apps for your computer where the
  server has both: the Rust client and the app with the web client, as
  before.

**Chat**
- A bar above the message box puts in bold, italics, code, quotes and the
  rest.
- Do not disturb, from the menu beside your name: no sounds and no
  notifications until you switch it off.
- A right click opens a menu on messages, channels and servers.
- Files you attached wait in their channel while you look elsewhere.
- An identity file is never sent as an attachment.

**Voice and screens**
- A screen share can say what it shows.
- A share that changes its codec keeps moving for those already watching.
- You can choose the speakers, and a microphone you chose comes back when
  it is plugged in again.

**Games**
- Schrottdrift has new weapons and tools, among them bombs, a guided drone
  and an airstrike of shrapnel.

**Desktop app**
- The app updates itself only to versions signed with Schatter's release
  key, and no longer mentions any other. Before, any server you were
  connected to could offer a program of its own as an update, and pressing
  Update ran it. In an older version, press Update only if you trust the
  server the notice names.
- It holds less memory, above all while it waits in the tray.

**Keys**
- The keys of the native client: Ctrl+J joins voice or leaves it, Ctrl+M
  and Ctrl+D mute and deafen, Ctrl+E writes an ephemeral message,
  Ctrl+Shift+S shares the screen, Ctrl+, opens the settings, and more for
  voice channels, screens, channels, servers and games. In a browser they
  are Alt+Shift and a letter (Alt+Shift+J, M, D, …), so that the browser
  keeps all of its own Ctrl keys. Settings, Keys lists them.

## 0.1.13 (2026-12-01)

**Cases**
- What was in a case really waits for the opening now: it no longer
  shows on the shelf in the moment before the case starts to turn.
- When the server refuses to open a case, the collection says why (none
  left, collection full, cases off), and nothing else it says is taken
  for a refusal.
- Backgrounds pick their finish in a new way, so that finishes added
  later leave the ones there are alone. Many backgrounds change their
  finish once with this version; tier, colours and heat stay.
- Liquid metal is drawn smaller in the small tiles of the shelf.

**Profile**
- The picture behind your card reaches servers that were away when you
  chose or removed it.

## 0.1.12 (2026-12-01)

**Cases**
- What was in a case shows on the shelf only once the opening has shown
  it, no longer while the case is still turning.

## 0.1.11 (2026-12-01)

**Desktop app**
- The app can update itself. When a server offers a newer version, the
  notice has an Update button: the app loads the package, checks it, and
  asks before it restarts. On Windows and for an AppImage on Linux; also
  under Settings, About. Versions before this one still need the download
  once.

## 0.1.10 (2026-12-01)

**Cases**
- Time alone in a voice channel counts too.
- The timer to the next case keeps running while the collection is
  closed, and no longer starts over when it is opened again.

## 0.1.9 (2026-12-01)

**People**
- A new role, Mitglied (member), between guest and moderator. Moderators
  and above give and take it from a person's menu. Everyone who joins is
  a guest until then.
- The member list shows members and above; guests sit folded at the
  bottom and open with a click.

**Cases**
- Members and everyone above earn cases. Groups no longer decide it.
- The collection shows a timer to the next case.

## 0.1.8 (2026-12-01)

**Games**
- A second game, Schrottdrift: artillery, turn by turn, on floating islands
  of scrap. Two to eight play, each with a team of up to eight machines
  that walk, jump, shoot and have an ability of their own; the ground
  breaks, booms fall, crates bring items. At one window or with a channel,
  in the web client, the desktop app and the native client.
- The Games button lists the games, and for the one picked how many play.
  A game with a channel starts once as many sit down as it was invited
  for.

**Voice**
- A voice channel is joined with a double click; a single click opens
  its chat. A tap or the Enter key joins as before.
- A tone when you switch your microphone or the sound off or on.

**Direct messages**
- A plus in the direct messages picks whom to write to, without going
  back to a server.

**People**
- Everyone has a card: pointing at a person opens it, a click keeps it
  open. It has Message, Poke and, in a call, their volume. A right click
  opens everything else.
- The background of a card follows from the person's key, or is a
  picture of one's own (Settings → Profile).

**Cases**
- Time in a voice channel with someone else earns cases, at most four a
  day, for the members of a group the owner chooses. A case holds a
  background for one's card, in one of five tiers; the odds are shown
  where a case is opened.
- A collection of one's backgrounds, to wear one or throw one away.
- The owner can give cases, and switch them off.

## 0.1.7 (2026-11-30)

**Voice**
- Every voice channel has a chat of its own as well.
- The page of a voice channel shows who is in it, sitting around a fire
  that moves; shared screens stand beside it.
- A setting for less motion.

**Screen sharing**
- A shared game is never sent smaller than two thirds of its size.

## 0.1.6 (2026-11-30)

**Look**
- A new theme, Oxblood: a deep red ground with controls in #550101 and a
  gold accent. In the web client, the desktop app and the native client.

## 0.1.5 (2026-11-29)

**Direct messages**
- Direct messages have a place of their own in the server rail.

**Notifications**
- A bell with a list of what happened, including reactions to one's own
  messages.
- The taskbar icon can blink on chosen events (desktop app).

**Chat**
- Pictures open in a viewer of their own that zooms.
- Only what people wrote can be selected, and it copies cleanly.

**Look**
- An accent colour of one's own can be any colour, red included, and stays
  readable.
- The server tile is square and lines up with the name.

**Other**
- The patch notes are in Settings → About.
- Servers that cannot be reached are given up on, and every server can be
  removed.
- "Kick" reads "Kick from server".

## 0.1.4 (2026-11-25)

**Games**
- Pool at the tables, against someone on the same server, in the web
  client, the desktop app and the native client. Balls slide and roll, and
  the cue ball follows or comes back as on a real table. An admin switches
  the tables on.
- Games sit behind one button, and a running game stands where a watched
  screen does.

## 0.1.3 (2026-11-24)

**Native client 0.1.0**
- Schatter as a program written in Rust, without a browser inside: text,
  voice and screen sharing, in the web client's design, for Linux (X11 and
  Wayland). The server offers it for download next to the desktop app and
  it says when a newer release is there.

**Direct messages**
- Archived conversations are kept by the server, so the archive is the
  same on every device. What was archived in the browser before carries
  over by itself.

**Language**
- The web client and the desktop app speak English and German.

**Voice and screen sharing**
- The sound of a shared screen can be turned up to 200 %.
- A voice fault says what happened and what to do.
- Listening only and a moderator's mute are two different things.
- Someone who was deafened for a long time hears the others again at once.

**Chat**
- Poke someone to get their attention.
- Ephemeral messages: they are not kept by the server, and neither is what
  was typed for one as a draft.
- Scrolling back reaches the first message.
- Reply previews and reaction counts are checked against what was signed.
- Every entry of the audit log reads as a sentence, and moderators can page
  through all of it.

**Server**
- HTTPS is TLS 1.3 only.
- A refused name says why.
- Two moderators revoking one invite at once are logged once.

## 0.1.2 (2026-11-19)

**Direct messages**
- A direct message can be archived with a right-click. Archived ones sit in
  a row under the list and come back by themselves when a new message arrives.
- The list of direct messages can be folded.

**Settings**
- The settings are sorted into six tabs: Profile, Voice, Screen sharing,
  Messages, Appearance, About.
- Words that need it carry an explanation (dotted underline: hover, focus or tap).
- New: join voice muted.
- New: notifications without the message text.

**Look**
- Eight themes to choose from, with an accent colour of one's own.
- Small controls (message tools, reactions, counts) sit on the edge of what
  they belong to and no longer overlap, on touch screens too.
- The app's mark and the tray icons take the colours of the interface.

**Screen sharing**
- Sharing a game: 60 fps at full size from the first second, stereo sound,
  and a bitrate to pick.
- Pick the programs whose sound a share carries (Linux app). Shares from the
  Windows app carry sound at all.
- A switch for encoding on the graphics card (Linux app).
- A viewer on a bad connection no longer costs the others.
- One sees who watches one's stream, and a preview of one's own stream.

**Other**
- The app shows its version and says when a newer one is offered.
- Louder join and leave tones.
- What the server refuses is shown at once and no longer looks done.

**Server**
- Hardened after several reviews and a load test with broken clients:
  every change must be signed, malformed requests are refused.
- The operator sets limits for text per day, connections per minute and the
  number of bans.

## 0.1.1 (2026-11-17)

- Each voice can be turned up to 200 %.
- A screen share from the Linux app carries sound.
- The keys for mute and deafen work outside the window on Wayland too.
- The app has its own icon on the window, in the launcher and on the packages.

## 0.1.0 (2026-11-17)

First version of the desktop app for Linux and Windows.

**Desktop app**
- The client in a window of its own, with a tray icon that shows the voice
  state. Closing the window hides it.
- Keys for mute and deafen that work outside the window.
- System notifications that open the channel.
- A menu to pick the screen or window to share.
- The server offers the app for download and checks the file.

**Everything the web client could do by then**
- Voice channels with a noise gate that listens for a voice, and a
  microphone test.
- Screen sharing, with full screen for watched screens.
- Text channels: edit, reply, react, mention, formatting, unread counts.
- Files in chat and a file browser.
- Direct messages, with blocking and a choice of who may write.
- Pictures for members and the server.
- Soundboard with sounds of one's own and the server's.
- Roles, per-channel permissions and channel groups.
- Moderation: timeout, kick, ban, delete, audit log.
