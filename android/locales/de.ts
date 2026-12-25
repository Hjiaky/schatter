import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.file.share': 'Teilen',
  'android.file.saved': 'Gespeichert.',
  'android.file.notSaved': 'Das Speichern ist fehlgeschlagen.',
  'android.file.zoomIn': 'Vergrößern',
  'android.file.zoomOut': 'Verkleinern',
};
export default de;
