import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.composer.blocked': 'Du hast {name} blockiert. Hebe das auf, um hier zu schreiben.',
  'android.screen.fill': 'Füllen',
  'android.screen.fit': 'Ganz zeigen',
  'android.screen.broken': 'Dieses Telefon kann das Bild nicht zeigen.',
};
export default de;
