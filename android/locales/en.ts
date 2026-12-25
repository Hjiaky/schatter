// Words only the Android app needs, English, the source language. Keys start with `android.`.
// Everything else is the web client's: client/src/locales. The build reads this form and no more:
// one `'key': 'text',` per entry, on one line or the text on the next.
export default {
  'android.voice.on': 'In voice',
  'android.voice.muted': 'In voice, muted',
  'android.voice.connecting': 'Connecting to voice…',
  'android.voice.reconnecting': 'Voice reconnecting…',
  'android.back': 'Back',
  'android.dm.blocked': 'You have blocked {name}.',
  'android.dm.blockedPeople': 'Blocked',
  'android.dm.gone': '{name} is no longer a member of this server. You can read here, but not write.',
  'android.dm.nobodyBlocked': 'You have not blocked anyone on this server.',
  'android.dm.undelivered': 'Your last message to {name} could not be delivered.',
};
