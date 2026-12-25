import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.voice.held': 'Pausiert, solange das Telefon belegt ist',
  'android.voice.noMic': 'Das Mikrofon ist nicht erlaubt, du hörst nur zu. Erlaube es in den Einstellungen deines Telefons, um zu sprechen.',
  'android.route.speaker': 'Lautsprecher',
  'android.route.earpiece': 'Hörmuschel',
  'android.route.wired': 'Kopfhörer',
  'android.route.bluetooth': 'Bluetooth',
  'android.back': 'Zurück',
  'android.call.open': 'Gespräch öffnen',
  'android.call.elsewhere': 'Du bist in {name}. Trittst du hier bei, verlässt du den Kanal.',
  'android.call.listen': 'Hier kannst du nur zuhören.',
  'android.call.alone': 'Sonst ist niemand hier.',
  'android.call.talk': 'Zum Sprechen halten',
  'android.call.talking': 'Die anderen hören dich',
  'android.call.mic': 'Mikrofon',
  'android.call.sound': 'Ton',
  'android.call.leave': 'Verlassen',
  'android.call.link.good': 'Gute Verbindung',
  'android.call.link.weak': 'Schwache Verbindung',
  'android.call.link.bad': 'Schlechte Verbindung',
};
export default de;
