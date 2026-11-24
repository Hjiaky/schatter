// English: words only the native client needs. Keys start with `native.`.
// The rest come from client/src/locales (build.rs).
export default {
  'native.gate.voice': 'Sends when I speak',
  'native.gate.always': 'Sends always',
  'native.gate.ptt': 'Push to talk',
  'native.gate.cleanOn': 'Noise filter on',
  'native.gate.cleanOff': 'Noise filter off',
  'native.gate.sensitivity': 'How readily the microphone opens',
  'native.mic.levelOpen': 'Speak: the bar should move. All of it goes to the others, also while you are quiet.',
  'native.mic.level':
    'Speak: the bar should move and turn to the accent colour. Stay quiet, or type: it should stay grey, as only a voice opens the microphone.',
  'native.saved': '{name} is saved.',
  'native.identity.file':
    'Your identity is kept in {path}. It is the file the web client exports and imports, so you can be the same person in both.',
  'native.device.default': 'System default',
  'native.device.output': 'Speakers or headphones',
  'native.share.what': 'What is shown',
  'native.share.pointer': 'Show the mouse pointer in the picture',
  'native.share.sound': 'Share the sound of the screen too',
  'native.tray.keep': 'Closing the window keeps Schatter running in the tray',
  'native.about.lead': 'The desktop program written in Rust. Same servers, same identity as the web client.',
  'native.share.screen': 'The whole screen',
  'native.share.monitor': 'Monitor {n} ({size})',
  'native.sound.ownHere': 'Your own sounds stay on this device.',
  'native.sound.editHint': 'A click gives a sound the next colour; after the last one it is taken away. A server sound is given to moderators, then admins, then taken away.',
  'native.share.portal': 'What you choose when you start sharing (your desktop asks)',
};
