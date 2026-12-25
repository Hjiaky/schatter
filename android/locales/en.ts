// Words only the Android app needs, English, the source language. Keys start with `android.`.
// Everything else is the web client's: client/src/locales. The build reads this form and no more:
// one `'key': 'text',` per entry, on one line or the text on the next.
export default {
  'android.voice.on': 'In voice',
  'android.voice.muted': 'In voice, muted',
  'android.voice.connecting': 'Connecting to voice…',
  'android.voice.reconnecting': 'Voice reconnecting…',
  'android.back': 'Back',
  'android.link.open': 'Open {link}',
  'android.link.failed': 'No app here opens this link.',
  'android.message.menu': 'Open menu',
  'android.message.original': 'Go to the original message',
  'android.message.unveil': 'Show spoilers',
  'android.reaction.give': 'React with {emoji}',
  'android.reaction.take': 'Take back {emoji}',
  'android.reaction.who': 'Show who reacted',
  'android.game.onComputer': 'This game is played on a computer.',
};
