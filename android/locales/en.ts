// Words only the Android app needs, English, the source language. Keys start with `android.`.
// Everything else is the web client's: client/src/locales. The build reads this form and no more:
// one `'key': 'text',` per entry, on one line or the text on the next.
export default {
  'android.voice.on': 'In voice',
  'android.voice.muted': 'In voice, muted',
  'android.voice.connecting': 'Connecting to voice…',
  'android.voice.reconnecting': 'Voice reconnecting…',
  'android.back': 'Back',
  'android.sound.search': 'Find a sound',
  'android.sound.playing': 'Playing: {name}',
  'android.sound.stop': 'Stop',
  'android.sound.ownHere': 'Your own sounds stay on this phone.',
  'android.sound.notKept': 'The sound could not be kept on this phone.',
  'android.sound.notRead': 'This file could not be read.',
  'android.sound.hexColour': 'Any colour: #rrggbb',
  'android.sound.slotsNote': "The sounds stay on each member's device; the owner has as many as an admin.",
};
