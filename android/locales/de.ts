import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',
  'android.message.select': 'Text auswählen',
  'android.message.reactions': 'Reaktionen',
  'android.message.reactionsNone': 'Niemand hat auf diese Nachricht reagiert.',
  'android.eph.explain':
    'Nur für alle, die beim Senden online waren. Der Server speichert sie nicht; hier ist sie weg, wenn die Zeit abläuft oder die App endet.',
  'android.eph.open': 'Öffnen',
  'android.eph.elsewhere': 'Sie wird in einer anderen App geöffnet, die sie lesen und auch behalten kann.',
  'android.eph.noApp': 'Keine App auf diesem Telefon kann das.',
};
export default de;
