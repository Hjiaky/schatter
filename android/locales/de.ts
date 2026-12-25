import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.identity.setAside':
    'Auf diesem Telefon war eine Identität gespeichert, die sich nicht lesen ließ. Sie bleibt unverändert aufbewahrt, wird nie überschrieben und bei jedem Start der App erneut versucht. Wenn du deine Identität exportiert hast, wähle die Datei hier aus.',
  'android.identity.notKept': 'Dieses Telefon konnte deine Identität nicht speichern. Sie geht verloren, wenn die App endet.',
  'android.file.noChooser': 'Auf diesem Telefon gibt es keine App, mit der sich eine Datei auswählen lässt.',
  'android.add.paste': 'Einfügen',
  'android.add.nothing': 'Es gibt keinen Text zum Einfügen.',
  'android.add.who': 'Dort auftreten als',
  'android.scan.start': 'QR-Code scannen',
  'android.scan.hint': 'Halte die Kamera auf den QR-Code einer Einladung.',
  'android.scan.picture': 'Was die Kamera sieht',
  'android.scan.denied': 'Schatter darf die Kamera nicht nutzen. Du kannst es in den Einstellungen deines Telefons erlauben.',
  'android.scan.failed': 'Die Kamera lässt sich gerade nicht nutzen.',
};
export default de;
