// Words only the Android app needs, English, the source language. Keys start with `android.`.
// Everything else is the web client's: client/src/locales. The build reads this form and no more:
// one `'key': 'text',` per entry, on one line or the text on the next.
export default {
  'android.voice.on': 'In voice',
  'android.voice.muted': 'In voice, muted',
  'android.voice.connecting': 'Connecting to voice…',
  'android.voice.reconnecting': 'Voice reconnecting…',
  'android.back': 'Back',
  'android.attach.photos': 'Photos and videos',
  'android.attach.camera': 'Take a photo',
  'android.attach.files': 'Files',
  'android.file.open': 'Open',
  'android.file.share': 'Share…',
  'android.file.pause': 'Pause {name}',
  'android.file.saved': 'Saved.',
  'android.file.notSaved': 'The file could not be saved.',
  'android.file.noApp': 'No app on this phone can do that.',
  'android.file.onlySaved': 'A file of this kind is only saved, not opened.',
  'android.files.sort': 'Sort by',
  'android.share.title': 'Send where?',
  'android.share.nowhere': 'There is no channel you can send files to.',
};
