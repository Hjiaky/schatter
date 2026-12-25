import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.screen.fill': 'Füllen',
  'android.screen.fit': 'Ganz zeigen',
  'android.screen.broken': 'Dieses Telefon kann das Bild nicht zeigen.',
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
