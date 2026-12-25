import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.chat.unreadFrom': 'Neue Nachrichten',
  'android.chat.new_one': '{count} neue Nachricht',
  'android.chat.new_other': '{count} neue Nachrichten',
  'android.back': 'Zurück',
};
export default de;
