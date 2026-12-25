import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.sound.search': 'Sound finden',
  'android.sound.playing': 'Läuft: {name}',
  'android.sound.stop': 'Stoppen',
  'android.sound.ownHere': 'Deine eigenen Sounds bleiben auf diesem Handy.',
  'android.sound.notKept': 'Der Sound ließ sich auf diesem Handy nicht aufbewahren.',
  'android.sound.notRead': 'Diese Datei ließ sich nicht lesen.',
  'android.sound.hexColour': 'Jede Farbe: #rrggbb',
  'android.sound.slotsNote': 'Die Sounds bleiben auf dem Gerät des Mitglieds; der Besitzer hat so viele wie ein Admin.',
};
export default de;
