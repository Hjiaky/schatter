import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.attach.photos': 'Fotos und Videos',
  'android.attach.camera': 'Foto aufnehmen',
  'android.attach.files': 'Dateien',
  'android.file.open': 'Öffnen',
  'android.file.share': 'Teilen …',
  'android.file.pause': '{name} anhalten',
  'android.file.saved': 'Gespeichert.',
  'android.file.notSaved': 'Die Datei konnte nicht gespeichert werden.',
  'android.file.noApp': 'Dafür gibt es auf diesem Gerät keine App.',
  'android.file.onlySaved': 'Eine solche Datei wird nur gespeichert, nicht geöffnet.',
  'android.files.sort': 'Sortieren nach',
  'android.share.title': 'Wohin senden?',
  'android.share.nowhere': 'Es gibt keinen Kanal, in den du Dateien senden kannst.',
};
export default de;
