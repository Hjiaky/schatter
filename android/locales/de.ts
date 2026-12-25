import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.dm.blocked': 'Du hast {name} blockiert.',
  'android.dm.blockedPeople': 'Blockiert',
  'android.dm.gone': '{name} ist kein Mitglied dieses Servers mehr. Du kannst hier lesen, aber nicht schreiben.',
  'android.dm.nobodyBlocked': 'Du hast auf diesem Server niemanden blockiert.',
  'android.dm.undelivered': 'Deine letzte Nachricht an {name} konnte nicht zugestellt werden.',
};
export default de;
