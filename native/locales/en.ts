// English: words only the native client needs. Keys start with `native.`.
// The rest come from client/src/locales (build.rs).
export default {
  'native.mic.level':
    'Speak: the bar should move and turn to the accent colour. Stay quiet, or type: it should stay grey, as only a voice opens the microphone.',
  'native.saved': '{name} is saved.',
  'native.theme.glass': 'Glass',
  'native.theme.glassClear': 'Clear glass',
  'native.theme.glassClearHint':
    'From the next start of Schatter on, what is behind the window shows through it, where the desktop lets a window be seen through; blurred where the desktop can blur (Windows 11, some Wayland desktops). Until then the glass keeps its own light.',
  'native.theme.metal': 'Liquid metal',
  'native.identity.file':
    'Your identity is kept in {path}. It is the file the web client exports and imports, so you can be the same person in both.',
  'native.device.output': 'Speakers or headphones',
  'native.share.what': 'What is shown',
  'native.share.pointer': 'Show the mouse pointer in the picture',
  'native.share.sound': 'Share the sound of the screen too',
  'native.share.gone':
    'What was chosen to share is not there any more. Choose again: right click on “Share your screen”.',
  'native.share.windowNote':
    'A window is shared as the part of the screen it covers: whatever lies over it is shared too.',
  'native.share.choose': 'right click: what is shown',
  'native.tray.keep': 'Closing the window keeps Schatter running in the tray',
  'native.share.screen': 'The whole screen',
  'native.share.monitor': 'Monitor {n} ({size})',
  'native.sound.ownHere': 'Your own sounds stay on this device.',
  'native.sound.editHint': 'Click a sound to rename it, give it a colour or take it away.',
  'native.share.portal': 'What you choose when you start sharing (your desktop asks)',
  'native.people.details': 'Details',
  'native.game.off': 'Games with others are switched off on this server.',
  'native.game.join': 'Join the game',
  'native.game.noteOff': 'Games are switched off on this server.',
  'native.game.noteMissing': 'This program does not have {name} ({hash}).',
  'native.apps.heading': 'Your apps',
  'native.apps.folder': 'Open apps folder',
  'native.apps.where': 'Apps are .wasm files you put in {path}. They are listed here.',
  'native.apps.leftOut_one': '{count} more file was not read',
  'native.apps.leftOut_other': '{count} more files were not read',
  'native.apps.open': 'Open',
  'native.apps.from': '{file}, from your apps folder',
  'native.apps.seatTurn': 'Player {n}’s turn',
  'native.apps.yourTurn': 'Your turn',
  'native.game.noteMine': 'Your invitation.',
  'native.game.noteHere': 'You are at this table.',
  'native.game.noGame': 'No game to join in this channel.',
  'native.audit.serverWord': 'not signed: only the server says so',
};
