// English, the source language. Keys start with `voice.`.
export default {
  'voice.stage.label': 'Shared screens',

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
  'voice.tile.stopWatchingLabel': 'Stop watching the screen of {name}',
  'voice.tile.stopWatching': 'Stop watching',

  'voice.preview.openLabel': 'Your shared screen. Open it larger',
  'voice.preview.open': 'Open larger',
  'voice.preview.title': 'Your shared screen',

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
  'voice.media.other': 'Could not start voice.',

  'voice.err.notConnected': 'Not connected to the server.',
  'voice.err.connectFailed': 'Voice could not connect. The server may be unreachable over UDP.',
  'voice.err.negotiation': 'Voice negotiation failed.',
  'voice.err.lost': 'Voice connection lost.',
  'voice.err.closed': 'Voice connection closed ({reason}).',

  'voice.unsupported.browser': 'This browser does not support voice.',
  'voice.unsupported.secure': 'Voice needs a secure connection. Open this server over HTTPS (or via localhost) to use the microphone.',

  'voice.share.failed': 'The screen could not be shared.',
  'voice.share.noSound': 'Shared without sound: this system cannot keep the call out of it.',
  'voice.share.detail': '{width} × {height} at {fps} fps, {mbit} Mbit/s, {codec}.',
  'voice.share.detailGpu': '{width} × {height} at {fps} fps, {mbit} Mbit/s, {codec}, encoded by the graphics card.',
  'voice.share.detailCpu': '{width} × {height} at {fps} fps, {mbit} Mbit/s, {codec}, encoded by the processor.',
  'voice.share.limitCpu': 'The processor cannot keep up with more.',
  'voice.share.limitBandwidth': 'The connection does not carry more.',

  'voice.soundboard.failed': 'This sound could not be played.',
} as const;
