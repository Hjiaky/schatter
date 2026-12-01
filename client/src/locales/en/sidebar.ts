// English, the source language. Keys start with `sidebar.`.
export default {
  // The server menu, above the channel list.
  'sidebar.menu.invite': 'Invite people',
  'sidebar.menu.files': 'Files',
  'sidebar.menu.groups': 'Groups and access',
  'sidebar.menu.notifications': 'Notifications',
  'sidebar.menu.moderation': 'Moderation',
  'sidebar.menu.serverSettings': 'Server settings',
  'sidebar.menu.copyAddress': 'Copy address',
  'sidebar.menu.leaveServer': 'Leave server',
  'sidebar.menu.removeFromList': 'Remove from list',

  // Confirmations.
  'sidebar.confirm.deleteTitle': 'Delete {name}?',
  'sidebar.confirm.deleteTextBody': 'The channel and all of its messages are removed for everyone.',
  'sidebar.confirm.deleteVoiceBody': 'Everyone in the channel is disconnected.',
  'sidebar.confirm.deleteVoiceTextBody': 'Everyone in the channel is disconnected, and all of its messages are removed for everyone.',
  'sidebar.confirm.leaveTitle': 'Leave {name}?',
  'sidebar.confirm.leaveBody': 'You stop being a member and need an invite to come back. Your messages stay, with your name.',
  'sidebar.confirm.leave': 'Leave',
  'sidebar.confirm.removeTitle': 'Remove {name}?',
  'sidebar.confirm.removeBody': 'It disappears from your list. Your membership on the server stays, and you can add it again any time.',

  // Sections and channels.
  'sidebar.section.directMessages': 'Direct messages',
  'sidebar.section.archived': 'Archived',
  'sidebar.dm.none': 'No direct messages yet. Start one with the plus above.',
  'sidebar.dm.new': 'New direct message',
  'sidebar.dm.search': 'Find a member',
  'sidebar.dm.nobody': 'Nobody found.',
  'sidebar.channel.joinHint': 'Click opens the chat, double-click joins',
  'sidebar.dm.pick': 'Pick a conversation on the left.',
  'sidebar.section.archivedDms': 'Archived direct messages',
  'sidebar.dm.archive': 'Archive the conversation with {name}',
  'sidebar.dm.archiveShort': 'Archive',
  'sidebar.dm.unarchive': 'Take the conversation with {name} out of the archive',
  'sidebar.dm.unarchiveShort': 'Unarchive',
  'sidebar.section.text': 'Text',
  'sidebar.section.textChannels': 'Text channels',
  'sidebar.section.voice': 'Voice',
  'sidebar.section.voiceChannels': 'Voice channels',
  'sidebar.channel.newText': 'New text channel',
  'sidebar.channel.newVoice': 'New voice channel',
  'sidebar.channel.chat': 'Messages of {name}',
  'sidebar.channel.files': 'Files of {name}',
  'sidebar.channel.settings': 'Settings of {name}',
  'sidebar.channel.delete': 'Delete {name}',
  'sidebar.unread': 'Unread',
  'sidebar.mentions_one': '{count} mention',
  'sidebar.mentions_other': '{count} mentions',

  // The server picture above the channels.
  'sidebar.banner.show': 'Show the server picture',
  'sidebar.banner.hide': 'Hide the server picture',

  // People in a voice channel.
  'sidebar.occupant.mutedByModerator': 'Muted by a moderator',
  'sidebar.occupant.listenOnly': 'May not speak here',
  'sidebar.occupant.deafened': 'Deafened',
  'sidebar.occupant.muted': 'Muted',
  'sidebar.occupant.sharing': 'Sharing a screen',
  'sidebar.screen.stopWatching': 'Stop watching the screen of {name}',
  'sidebar.screen.watch': 'Watch the screen of {name}',
  'sidebar.screen.stopWatchingShort': 'Stop watching',
  'sidebar.screen.watchShort': 'Watch screen',
  'sidebar.volume.label': 'Volume of {name}: {percent} %',

  // The voice panel.
  'sidebar.voice.sharing': 'Sharing your screen',
  'sidebar.voice.connected': 'Voice connected',
  'sidebar.voice.listenOnly': 'May not speak here',
  'sidebar.voice.connecting': 'Connecting',
  'sidebar.voice.reconnecting': 'Reconnecting',
  'sidebar.voice.unavailable': 'Voice unavailable',
  'sidebar.voice.mute': 'Mute',
  'sidebar.voice.unmute': 'Unmute',
  'sidebar.voice.deafen': 'Deafen',
  'sidebar.voice.undeafen': 'Undeafen',
  'sidebar.voice.soundboard': 'Soundboard',
  'sidebar.voice.share': 'Share your screen',
  'sidebar.voice.noShare': 'You may not share your screen here',
  'sidebar.voice.stopShare': 'Stop sharing your screen',
  'sidebar.voice.stopShareShort': 'Stop sharing',
  'sidebar.voice.leave': 'Leave voice',
  'sidebar.dismiss': 'Dismiss',
  'sidebar.share.menu': 'What you share',
  'sidebar.share.question': 'What do you share?',
  'sidebar.share.detail': 'Text and code, kept sharp',
  'sidebar.share.motion': 'A game or video, kept smooth',

  // The user panel at the bottom.
  'sidebar.user.settings': 'Settings',

  // The server rail.
  'sidebar.rail.servers': 'Servers',
  'sidebar.rail.unread': 'Unread messages',
  'sidebar.addServer': 'Add a server',

  // Connection states, shown instead of a chat.
  'sidebar.nav.open': 'Open navigation',
  'sidebar.conn.addToBegin': 'Add a server to begin.',
  'sidebar.conn.inviteOnly': 'This server is invite-only.',
  'sidebar.conn.inviteField': 'Invite link or code',
  'sidebar.conn.join': 'Join',
  'sidebar.conn.trustIdentity': 'Trust the new identity',
  'sidebar.conn.tryAgain': 'Try again',
  'sidebar.conn.offline': '{name} cannot be reached. Trying again (attempt {tries} of {limit}).',
  'sidebar.conn.tryNow': 'Try now',
  'sidebar.conn.noChannels': 'No text channels here yet.',
  'sidebar.conn.connecting': 'Connecting to {name}',

  // The first-run screen.
  'sidebar.welcome.name': 'What should people call you?',
  'sidebar.welcome.continue': 'Continue',
  'sidebar.welcome.hint': 'No account, no email. Your identity is a key that stays on this device.',

  // The app's own notices, at the top of the window.
  'sidebar.app.desktopNotice': 'Version {version} of the app is available from {server}. <link>Download</link>',
  'sidebar.app.updateReady': 'A new version of Schatter is ready on this server.',
  'sidebar.app.reload': 'Reload',
  'sidebar.app.later': 'Later',
  'sidebar.app.closePanel': 'Close panel',

  'sidebar.user.collection': 'Your collection',
  'sidebar.user.collectionWaiting_one': 'Your collection: {count} case to open',
  'sidebar.user.collectionWaiting_other': 'Your collection: {count} cases to open',
} as const;
