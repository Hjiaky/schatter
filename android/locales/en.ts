// Words only the Android app needs, English, the source language. Keys start with `android.`.
// Everything else is the web client's: client/src/locales. The build reads this form and no more:
// one `'key': 'text',` per entry, on one line or the text on the next.
export default {
  'android.voice.on': 'In voice',
  'android.voice.muted': 'In voice, muted',
  'android.voice.connecting': 'Connecting to voice…',
  'android.voice.reconnecting': 'Voice reconnecting…',
  'android.back': 'Back',
  'android.message.select': 'Select text',
  'android.message.reactions': 'Reactions',
  'android.message.reactionsNone': 'Nobody has reacted to this message.',
  'android.eph.explain':
    'Only for those who were online when it was sent. The server does not store it; here it is gone when the time runs out or the app ends.',
  'android.eph.open': 'Open',
  'android.eph.elsewhere': 'It opens in another app, which gets to read it and may keep it.',
  'android.eph.noApp': 'No app on this phone can do that.',
};
