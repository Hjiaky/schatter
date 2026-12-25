// English, the source language. Keys start with `voice.`.
export default {
  'voice.stage.label': 'Shared screens',
  'voice.people.label': 'People in {name}',
  'voice.people.none': 'Nobody is in {name}.',
  'voice.people.join': 'Join voice',

  'voice.tile.waiting': 'Waiting for the screen',
  'voice.tile.volume': 'Volume of the screen of {name}: {percent} %',
  'voice.tile.percent': '{percent} %',
  'voice.tile.unmuteLabel': 'Unmute the screen of {name}',
  'voice.tile.muteLabel': 'Mute the screen of {name}',
  'voice.tile.unmute': 'Unmute',
  'voice.tile.mute': 'Mute',
  'voice.tile.allFull': 'All screens in full screen',
  'voice.tile.leaveFull': 'Leave full screen',
  'voice.tile.fullScreen': 'Full screen',
  'voice.tile.apart': 'In a window of its own',
  'voice.tile.back': 'Back into the app',
  'voice.tile.apartRefused': 'Could not open a window. Allow pop-ups for this page.',
  'voice.tile.stopWatchingLabel': 'Stop watching the screen of {name}',
  'voice.tile.stopWatching': 'Stop watching',

  'voice.preview.openLabel': 'Your shared screen. Open it larger',
  'voice.preview.open': 'Open larger',
  'voice.preview.title': 'Your shared screen',

  'voice.title.showing': '{name} is showing: {title}',
  'voice.title.short': 'showing: {title}',
  'voice.title.label': 'What you are showing',
  'voice.title.placeholder': 'A title, such as the name of the game',
  'voice.title.hint': 'Everyone who sees this channel reads this title, and so does the server.',
  'voice.title.remove': 'Remove the title',

  'voice.sound.tip': 'Viewers hear these programs along with the picture. Your voice is sent as always and is not part of this.',
  'voice.sound.label': 'With sound from',
  'voice.sound.every': 'Every program',
  'voice.sound.notPlaying': 'not playing now',
  'voice.sound.empty': 'Nothing is playing right now. A program appears here once it makes a sound.',

  'voice.closed.moved': 'Voice was taken over by another of your devices.',
  'voice.closed.channelDeleted': 'The voice channel was deleted.',
  'voice.closed.kicked': 'A moderator disconnected you from voice.',
  'voice.closed.timedOut': 'You are timed out and cannot be in voice.',
  'voice.closed.noAccess': 'You no longer have access to this voice channel.',
  'voice.closed.gaveUp': 'Voice ended: {server} is no longer connected.',

  'voice.media.denied': 'Microphone access was denied. Allow it in your browser to talk.',
  'voice.media.noDevice': 'No microphone was found.',
  'voice.media.inUse': 'The microphone is in use by another application.',
  'voice.media.other': 'Voice could not be started. Try again, or reload the page.',

  // Why voice is not there, each with what to do about it. "Join again" is a click on the channel.
  'voice.err.notConnected': 'The server is not connected. Join again once it is back.',
  'voice.err.connectFailed':
    'Voice could not connect, though text does. Something between you and the server blocks it: try another network, or tell whoever runs the server.',
  'voice.err.setup': 'The voice connection could not be set up. Join again, or reload the page.',
  'voice.err.lost': 'The voice connection was lost. Check your network and join again.',
  'voice.err.afresh': 'The voice connection had to start over and did not come back. Join again.',
  'voice.err.server': 'Voice stopped because of a fault on the server. Join again.',
  'voice.err.ended': 'The server ended the voice connection. Join again.',

  'voice.unsupported.browser': 'This browser does not support voice.',
  'voice.unsupported.secure': 'Voice needs a secure connection. Open this server over HTTPS (or via localhost) to use the microphone.',

  'voice.mic.lost': 'The microphone went away. Voice now uses the one the system has.',
  'voice.mic.back': 'The chosen microphone is back.',
  'voice.share.failed': 'The screen could not be shared.',
  'voice.share.noSound': 'Shared without sound: this system cannot keep the call out of it.',
  'voice.share.detail': '{width} × {height} at {fps} fps, {mbit} Mbit/s, {codec}.',
  'voice.share.detailGpu': '{width} × {height} at {fps} fps, {mbit} Mbit/s, {codec}, encoded by the graphics card.',
  'voice.share.detailCpu': '{width} × {height} at {fps} fps, {mbit} Mbit/s, {codec}, encoded by the processor.',
  'voice.share.limitCpu': 'The processor cannot keep up with more.',
  'voice.share.limitBandwidth': 'The connection does not carry more.',

  'voice.soundboard.failed': 'This sound could not be played.',
} as const;
