// Words only the Android app needs, English, the source language. Keys start with `android.`.
// Everything else is the web client's: client/src/locales. The build reads this form and no more:
// one `'key': 'text',` per entry, on one line or the text on the next.
export default {
  'android.voice.on': 'In voice',
  'android.voice.muted': 'In voice, muted',
  'android.voice.connecting': 'Connecting to voice…',
  'android.voice.reconnecting': 'Voice reconnecting…',
  'android.back': 'Back',
  'android.identity.setAside':
    'This phone held an identity that could not be read. It is kept as it was and never written over, and it is tried again each time the app starts. If you exported your identity, choose that file here.',
  'android.identity.notKept': 'This phone could not store your identity. It is lost when the app ends.',
  'android.file.noChooser': 'There is no app on this phone to choose a file with.',
  'android.add.paste': 'Paste',
  'android.add.nothing': 'There is no text to paste.',
  'android.add.who': 'Go there as',
  'android.scan.start': 'Scan a QR code',
  'android.scan.hint': 'Point the camera at the QR code of an invite.',
  'android.scan.picture': 'What the camera sees',
  'android.scan.denied': 'Schatter may not use the camera. You can allow it in the settings of your phone.',
  'android.scan.failed': 'The camera cannot be used right now.',
};
