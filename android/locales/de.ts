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
};
export default de;
