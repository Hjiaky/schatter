// Words only the Android app needs, English, the source language. Keys start with `android.`.
// Everything else is the web client's: client/src/locales. The build reads this form and no more:
// one `'key': 'text',` per entry, on one line or the text on the next.
export default {
  'android.voice.on': 'In voice',
  'android.voice.muted': 'In voice, muted',
  'android.voice.connecting': 'Connecting to voice…',
  'android.voice.reconnecting': 'Voice reconnecting…',
  'android.back': 'Back',

  'android.settings.noPicker': 'This phone has no app that offers files.',
  'android.settings.fileUnread': 'This file could not be read.',
  'android.settings.pictureUnreadable': 'This file is not a picture this phone can read.',
  'android.settings.pictureHint':
    'PNG, JPEG or GIF. Name and picture are this identity’s: the servers it goes to show them to their members.',
  'android.settings.phone': 'Open the phone’s settings',
  'android.settings.identity.exportTitle': 'Export “{name}”?',
  'android.settings.identity.exportBody':
    'Anyone who has the file can be you on every server. Save it where only you can reach it: not in a shared folder, and not in a chat.',
  'android.settings.identity.exportGo': 'Choose a place',
  'android.settings.identity.exported':
    'Exported. Anyone who has this file can be you on every server: keep it where only you can reach it.',
  'android.settings.identity.exportFailed': 'Your identity could not be exported to that place. If an empty file is there now, delete it.',
  'android.settings.identity.locked':
    'An identity kept on this phone could not be opened. So that it is not written over, your identities cannot be changed for now. Restarting the phone may help.',
  'android.settings.identity.tooMany': 'You have as many identities as this app keeps.',
  'android.settings.identity.all': 'Your identities',
  'android.settings.identity.allHint':
    'Servers that see the same key know it is the same person. A new identity is not linked to your others.',
  'android.settings.identity.here': 'In use here',
  'android.settings.identity.new': 'New identity',
  'android.settings.identity.servers_one': 'on {count} server',
  'android.settings.identity.servers_other': 'on {count} servers',
  'android.settings.identity.nowhere': 'on no server yet',
  'android.settings.identity.about':
    'There is no account and no password. You are a <key>key</key> kept on this device, one per identity: servers that see the same key know it is the same person. To be the same person on another device, export it here and import it there. Whoever holds the file can be you, so keep it safe.',
  'android.settings.identity.already': '“{name}” is one of your identities already.',
  'android.settings.identity.importTitle': 'Keep the identity “{name}”?',
  'android.settings.identity.importBody':
    'Key {short}. It is kept beside your others, and goes to no server until you choose it for one, on its own page.',
  'android.settings.identity.import': 'Keep it',
  'android.settings.identity.added': 'Kept “{name}”. On its page you choose which servers it goes to.',
  'android.settings.identity.made': 'A new identity is kept, key {short}. On its page you choose which servers it goes to.',
  'android.settings.identity.goes': 'Servers it goes to',
  'android.settings.identity.goesAs': 'You are “{name}” there',
  'android.settings.identity.goesTip':
    'To a server another identity is another person: it may ask for an invite, and knows nothing of the one before.',
  'android.settings.identity.firstTip': 'Your first identity goes to every server no other was chosen for.',
  'android.settings.identity.remove': 'Forget this identity',
  'android.settings.identity.removeTitle': 'Forget “{name}”?',
  'android.settings.identity.removeBody':
    'Key {short}. Its servers are joined as {first} from now on. Without an exported file it cannot be brought back.',
  'android.settings.voice.pttHint': 'Others hear you only while you hold the talk button.',
  'android.settings.voice.level':
    'Speak: the bar should pass the line and change colour. Other sounds may pass it too, but only a voice opens the microphone. It listens only while this page is open, and nothing is sent.',
  'android.settings.voice.heard': 'You are in a call, and the others hear you now.',
  'android.settings.voice.notHeard': 'You are in a call, and the others do not hear you now. Speak to see whether that changes.',
  'android.settings.voice.ask': 'To see here how loud you are, Schatter needs the microphone.',
  'android.settings.voice.refused':
    'Android no longer asks for the microphone. You can allow it in the phone’s settings, under Permissions.',
  'android.settings.voice.allow': 'Allow the microphone',
  'android.settings.voice.noMic': 'The microphone cannot be used right now. Another app may have it.',
  'android.settings.messages.notify': 'Notify me about new messages',
  'android.settings.messages.denied': 'Android does not let Schatter show notifications. You can allow them in the phone’s settings.',
  'android.settings.messages.which': 'Which messages count',
  'android.settings.messages.whichHint': 'Every one, only mentions or none: chosen per server and per channel.',
  'android.settings.about.version': 'Schatter for Android <mono>{version}</mono>, build <mono>{build}</mono>',
  'android.settings.about.notices': 'Licences',
  'android.settings.about.noticesHint': 'Software of others in this app',
  'android.settings.about.changesHint':
    'What changed in Schatter, newest first. Not all of it concerns this app: games, for one, are played on a computer.',
  'android.settings.about.included': 'This app',
  'android.settings.about.folded': 'Folded',
  'android.settings.about.unfolded': 'Unfolded',
};
