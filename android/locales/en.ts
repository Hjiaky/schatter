// Words only the Android app needs, English, the source language. Keys start with `android.`.
// Everything else is the web client's: client/src/locales. The build reads this form and no more:
// one `'key': 'text',` per entry, on one line or the text on the next.
export default {
  'android.voice.on': 'In voice',
  'android.voice.muted': 'In voice, muted',
  'android.voice.connecting': 'Connecting to voice…',
  'android.voice.reconnecting': 'Voice reconnecting…',
  'android.voice.held': 'On hold while the phone is busy',
  'android.voice.noMic': 'The microphone is not allowed, so you only listen. Allow it in the settings of your phone to talk.',
  'android.route.speaker': 'Loudspeaker',
  'android.route.earpiece': 'Earpiece',
  'android.route.wired': 'Headphones',
  'android.route.bluetooth': 'Bluetooth',
  'android.back': 'Back',
};
