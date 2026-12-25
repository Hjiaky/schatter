import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.link.open': '{link} öffnen',
  'android.link.failed': 'Keine App hier öffnet diesen Link.',
  'android.message.menu': 'Menü öffnen',
  'android.message.original': 'Zur ursprünglichen Nachricht',
  'android.message.unveil': 'Spoiler zeigen',
  'android.reaction.give': 'Mit {emoji} reagieren',
  'android.reaction.take': '{emoji} zurücknehmen',
  'android.reaction.who': 'Zeigen, wer reagiert hat',
  'android.game.onComputer': 'Dieses Spiel wird am Computer gespielt.',
};
export default de;
