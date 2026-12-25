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
  'android.call.open': 'Open the call',
  'android.call.elsewhere': 'You are in {name}. Joining here leaves it.',
  'android.call.listen': 'You may only listen here.',
  'android.call.alone': 'Nobody else is here.',
  'android.call.talk': 'Hold to talk',
  'android.call.talking': 'The others hear you',
  'android.call.mic': 'Mic',
  'android.call.sound': 'Sound',
  'android.call.leave': 'Leave',
  'android.call.link.good': 'Good connection',
  'android.call.link.weak': 'Weak connection',
  'android.call.link.bad': 'Bad connection',
};
