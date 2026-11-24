# Patch notes

The version number belongs to the desktop app. The web client is served by
the server and gets the same changes as soon as the server is updated.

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
