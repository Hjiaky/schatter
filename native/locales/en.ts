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
  'native.device.micLost': 'The microphone is gone. Now in use: {name}.',
  'native.device.micLostNone': 'The microphone is gone, and there is no other one.',
  'native.device.outLost': 'The speakers or headphones are gone. Now in use: {name}.',
  'native.device.outLostNone': 'The speakers or headphones are gone, and there are no others.',
  'native.device.notTaken': '{wanted} could not be opened. Now in use: {name}.',
  'native.share.what': 'What is shown',
  'native.share.pointer': 'Show the mouse pointer in the picture',
  'native.share.sound': 'Share the sound of the screen too',
  'native.people.lossUp': 'Packets lost, sending',
  'native.people.lossDown': 'Packets lost, receiving',
  'native.people.sentInAll': 'Sent in all',
  'native.people.receivedInAll': 'Received in all',
  'native.watch.most': 'No more than {n} screens are watched at once.',
  'native.share.gone':
    'What was chosen to share is not there any more. Choose again: right click on “Share your screen”.',
  'native.share.windowNote':
    'A window is shared as the part of the screen it covers: whatever lies over it is shared too.',
  'native.share.more': 'Screen, pointer and sound',
  'native.tray.keep': 'Closing the window keeps Schatter running in the tray',
  'native.share.screen': 'The whole screen',
  'native.share.monitor': 'Monitor {n} ({size})',
  'native.sound.ownHere': 'Your own sounds stay on this device.',
  'native.share.portal': 'What you choose when you start sharing (your desktop asks)',
  'native.share.portalAsk': 'Ask me which screen again',
  'native.share.portalAskNote':
    'Your desktop remembers the screen you chose. The next share asks again.',
  'native.people.details': 'Details',
  'native.game.off': 'Games with others are switched off on this server.',
  'native.game.join': 'Join the game',
  'native.game.noteOff': 'Games are switched off on this server.',
  'native.game.noteMissing': 'This program does not have that game.',
  'native.game.noteMine': 'Your invitation.',
  'native.game.noteHere': 'You are at this table.',
  'native.game.noGame': 'No game to join in this channel.',
  'native.audit.serverWord': 'not signed: only the server says so',
  'native.about.changesHint':
    'Each version of the desktop app, newest first. This program counts its own versions: the one running is {version}, and none of these is it. The web client gets the same changes when its server is updated.',
  'native.moved.taken': 'Taken over from the desktop app: {what}. The desktop app keeps its own and goes on working.',
  'native.moved.identity': 'your identity',
  'native.moved.servers_one': 'one server',
  'native.moved.servers_other': '{count} servers',
  'native.moved.settings': 'your settings',
  'native.moved.picture': 'your picture',
  'native.moved.failed':
    'What the desktop app keeps could not be read ({why}). To be the same person here, export your identity there (Settings → Profile → Export to a file) and import it here (Settings → Profile → Import from a file).',
  'native.moved.soundsTaken_one': 'one of your sounds',
  'native.moved.soundsTaken_other': '{count} of your sounds',
  'native.moved.sounds_one':
    'One of your sounds of the soundboard could not be taken over from the desktop app: add it here again.',
  'native.moved.sounds_other':
    '{count} of your sounds of the soundboard could not be taken over from the desktop app: add them here again.',
  'native.moved.soundsFailed':
    'Your own sounds of the soundboard could not be read from the desktop app ({why}): add them here again.',
  'native.share.noH264':
    'Someone watching cannot show this share. This program sends H.264 only, and their connection takes something else, so they see no picture.',
  'native.sound.hexColour': 'Any colour: #rrggbb',
  'native.sound.tooMany': 'That is as many sounds as this program keeps.',
  'native.sound.notStored': 'The sound could not be kept: {why}',
  'native.updated': 'Schatter is now version {version}.',
  'native.fault.identity.title': 'Your identity could not be read',
  'native.fault.identity.body':
    'Schatter could not read the file that holds your identity, and has left it as it is: a new identity made over it would be another person. Repair the file or move it away, then start Schatter again. {why}',
  'native.file.stop': 'Stop {name}',
  'native.file.failedLarge': 'This file is too large to play here. Download it instead.',
  'native.file.failedLong': 'This sound is too long to play here. Download it instead.',
  'native.file.failedSound': 'This file cannot be played here. Download it instead.',
  'native.file.failedFetch': 'The file could not be fetched, or it is not the one that was sent.',
};
