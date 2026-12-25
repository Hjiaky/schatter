# The work, in twenty packages

The ground is laid (README.md). Each package brings one part to where the web
client is; `client/src` says how it behaves, `native/src` often how it is done
in Rust. A package owns the files named here and changes others only where it
has to, in few lines. What another package builds is used through what is
there now, even while that does nothing yet.

This file goes when the packages are in.

| # | Package | Owns | What it is |
|---|---|---|---|
| 1 | voice engine | `rust/src/voice.rs`, `rust/tests/voice.rs` | the call: join, leave, mute, deafen, gate with push to talk, Opus, mixer and volumes, speaking, link, watched screens as encoded pictures, rejoining after a loss, why it ended. After `native/src/net.rs` (`join`, `voice_event`, `levels`). The shapes in `voice.rs` are the contract; `Native.picture` is its to add |
| 2 | voice on the phone | `platform/VoiceService.kt`, `Sound.kt`, `AudioRoute.kt`, the manifest | recorder and player (`AudioRecord` as VOICE_COMMUNICATION, `AudioTrack`) while the call is on, the microphone's permission, the foreground service with mute and leave, loudspeaker, earpiece, headset, Bluetooth, audio focus, a phone call in between |
| 3 | voice stage | `ui/voice/VoiceScreen.kt`, `Call.kt` | a voice channel: who is in it, join, its chat; `VoicePanel` in the sidebar; a bar over the chat while in a call; the page of the call; one person's volume |
| 4 | shared screens | `ui/voice/Screen.kt`, `platform/ScreenDecoder.kt` | watching: decoder (`MediaCodec`) onto a surface, keyframes, fit and fill, two fingers, full screen, turned, who watches, its sound; picture in picture if it comes easily. Sharing the phone's own screen: not now |
| 5 | soundboard and tones | `ui/voice/Soundboard.kt`, `platform/Tones.kt`, `rust/src/sounds.rs` | the soundboard as in `Soundboard.svelte`, playing into the call; the tones of `client/src/lib/sounds.svelte.ts` |
| 6 | pictures | `rust/src/media.rs`, `ui/parts/Pictures.kt`, `ui/files/Picture.kt` | avatars, icons, cards and files fetched, checked against their hash, kept within bounds, decoded within bounds; a picture large, with two fingers, save and share |
| 7 | files | `rust/src/upload.rs`, `ui/chat/Attach.kt`, `ui/chat/Attachments.kt`, `ui/files/Files.kt` | attachments in a message (pictures, sound and film with a player, other files), choosing and sending with progress, photos without their place, the file browser with folders |
| 8 | message row | `ui/chat/MessageRow.kt`, `RichText.kt`, `Reactions` as chips | a message as `Chat.svelte` draws it: marks, code, quotes, spoilers, links that open, mentions, reply line, reactions, edited, unsigned, bot commands, a game's announcement as one line |
| 9 | message list | `ui/chat/ChatScreen.kt`, `MessageList.kt` | paging both ways, jump to a message and back to the newest, days, the line where unread starts, read marks, messages not confirmed or refused, the header with its topic, the beginning of a channel |
| 10 | composer | `ui/chat/Composer.kt`, `Emoji.kt`, `React.kt` | writing: replies, editing, drafts, mentions while typing, formats, emoji with search, length, what one may not do and why |
| 11 | message menu and ephemerals | `ui/chat/MessageMenu.kt`, `Reactions.kt`, `Ephemeral.kt`, `rust/src/ephemeral.rs` | the menu of a message (react, reply, edit, copy, link, mark unread, delete, whose signature), who reacted; ephemeral messages with files, sent and received, and gone |
| 12 | navigation | `ui/shell/Shell.kt`, `Rail.kt`, `Sidebar.kt`, `ServerMenu.kt`, `ChannelMenu.kt`, `UserMenu.kt` | drawers that follow the finger, the rail with unread and mentions, channels with who is in voice, moving channels, menus, a wide screen (tablet, folded out) with the columns in view |
| 13 | conversations | `ui/shell/NewDm.kt`, `Conversations.kt` | direct messages over all servers, starting one, archive, blocking, who may write |
| 14 | people | `ui/people/*` | the member list in groups with guests folded, a person's card with everything of `PersonCard.svelte`, poking and being poked |
| 15 | server settings | `ui/server/ChannelSettings.kt`, `ServerSettings.kt`, `Invites.kt`, `Groups.kt` | making, renaming and deleting channels, who may do what in them, name and icon of the server, invites with link and QR code, groups, guest mode, cases switched |
| 16 | moderation | `ui/server/Moderation.kt` and files beside it | time-outs, kicks, bans, roles, purging, guests waiting, the audit log with whose signature holds |
| 17 | settings | `ui/settings/SettingsPage.kt` and files beside it | the tabs of `SettingsDialog.svelte` that a phone has: profile with picture and card, identities in and out, voice with a level meter, messages, appearance with an accent of one's own (`theme.js`), language, about with the patch notes |
| 18 | notifications | `platform/Notifier.kt`, `ui/settings/Notifications.kt`, `Inbox.kt` | what wants attention and how: notifications with reply and mark read, levels per server and channel, do not disturb, the bell's list; staying connected while the app is not in front, honestly and as the person chose |
| 19 | cards and cases | `ui/cards/*`, `rust/src/skin.rs` | the collection, opening a case, wearing one, gifts; the pictures out of `native/src/skin.rs` |
| 20 | first start and release | `ui/setup/*`, `platform/Store.kt`, `.github/workflows/android.yml`, the app's icon, `rust/tests/hostile.rs` | welcome with an identity file, adding a server by link, QR code or share, every state of a connection said well, an update over 0.2.0-rc1 that keeps identity and servers, CI, a signed release build, and the engine against a server that lies |
