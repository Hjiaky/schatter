import type en from './en';

const de: Record<keyof typeof en, string> = {
  'android.voice.on': 'Im Sprachkanal',
  'android.voice.muted': 'Im Sprachkanal, stummgeschaltet',
  'android.voice.connecting': 'Sprachkanal wird verbunden …',
  'android.voice.reconnecting': 'Sprachkanal wird neu verbunden …',
  'android.back': 'Zurück',

  'android.settings.noPicker': 'Dieses Telefon hat keine App, die Dateien anbietet.',
  'android.settings.fileUnread': 'Diese Datei konnte nicht gelesen werden.',
  'android.settings.pictureUnreadable': 'Diese Datei ist kein Bild, das dieses Telefon lesen kann.',
  'android.settings.pictureHint':
    'PNG, JPEG oder GIF. Name und Bild gehören zu dieser Identität: Die Server, auf die sie geht, zeigen sie ihren Mitgliedern.',
  'android.settings.phone': 'Einstellungen des Telefons öffnen',
  'android.settings.identity.exportTitle': '„{name}“ exportieren?',
  'android.settings.identity.exportBody':
    'Wer die Datei hat, kann auf jedem Server du sein. Speichere sie dort, wo nur du hinkommst: nicht in einem geteilten Ordner und nicht in einem Chat.',
  'android.settings.identity.exportGo': 'Ort wählen',
  'android.settings.identity.exported':
    'Exportiert. Wer diese Datei hat, kann auf jedem Server du sein: Bewahre sie dort auf, wo nur du hinkommst.',
  'android.settings.identity.exportFailed':
    'Deine Identität konnte nicht an diesen Ort exportiert werden. Falls dort jetzt eine leere Datei liegt, lösche sie.',
  'android.settings.identity.locked':
    'Eine Identität auf diesem Telefon ließ sich nicht öffnen. Damit sie nicht überschrieben wird, lassen sich deine Identitäten vorerst nicht ändern. Vielleicht hilft ein Neustart des Telefons.',
  'android.settings.identity.tooMany': 'Du hast so viele Identitäten, wie diese App aufbewahrt.',
  'android.settings.identity.all': 'Deine Identitäten',
  'android.settings.identity.allHint':
    'Server, die denselben Schlüssel sehen, wissen, dass es dieselbe Person ist. Eine neue Identität ist mit deinen anderen nicht verbunden.',
  'android.settings.identity.here': 'Hier in Verwendung',
  'android.settings.identity.new': 'Neue Identität',
  'android.settings.identity.servers_one': 'auf {count} Server',
  'android.settings.identity.servers_other': 'auf {count} Servern',
  'android.settings.identity.nowhere': 'noch auf keinem Server',
  'android.settings.identity.about':
    'Es gibt kein Konto und kein Passwort. Du bist ein <key>Schlüssel</key> auf diesem Gerät, einer je Identität: Server, die denselben Schlüssel sehen, wissen, dass es dieselbe Person ist. Um auf einem anderen Gerät dieselbe Person zu sein, exportiere sie hier und importiere sie dort. Wer die Datei hat, kann du sein, also bewahre sie sicher auf.',
  'android.settings.identity.already': '„{name}“ ist schon eine deiner Identitäten.',
  'android.settings.identity.importTitle': 'Die Identität „{name}“ behalten?',
  'android.settings.identity.importBody':
    'Schlüssel {short}. Sie wird neben deinen anderen aufbewahrt und geht auf keinen Server, bis du sie auf ihrer Seite für einen wählst.',
  'android.settings.identity.import': 'Behalten',
  'android.settings.identity.added': '„{name}“ aufbewahrt. Auf ihrer Seite wählst du, auf welche Server sie geht.',
  'android.settings.identity.made':
    'Eine neue Identität ist aufbewahrt, Schlüssel {short}. Auf ihrer Seite wählst du, auf welche Server sie geht.',
  'android.settings.identity.goes': 'Server, auf die sie geht',
  'android.settings.identity.goesAs': 'Dort bist du „{name}“',
  'android.settings.identity.goesTip':
    'Für einen Server ist eine andere Identität eine andere Person: Er fragt vielleicht nach einer Einladung und weiß nichts von der bisherigen.',
  'android.settings.identity.firstTip': 'Deine erste Identität geht auf jeden Server, für den keine andere gewählt wurde.',
  'android.settings.identity.remove': 'Diese Identität vergessen',
  'android.settings.identity.removeTitle': '„{name}“ vergessen?',
  'android.settings.identity.removeBody':
    'Schlüssel {short}. Ihre Server werden von nun an als {first} betreten. Ohne exportierte Datei lässt sie sich nicht zurückholen.',
  'android.settings.voice.pttHint': 'Andere hören dich nur, solange du die Sprechtaste gedrückt hältst.',
  'android.settings.voice.level':
    'Sprich: Der Balken sollte über die Linie hinausgehen und die Farbe wechseln. Andere Geräusche können das auch, aber nur eine Stimme öffnet das Mikrofon. Es hört nur zu, solange diese Seite offen ist, und nichts wird gesendet.',
  'android.settings.voice.heard': 'Du bist in einem Gespräch, und die anderen hören dich gerade.',
  'android.settings.voice.notHeard':
    'Du bist in einem Gespräch, und die anderen hören dich gerade nicht. Sprich, um zu sehen, ob sich das ändert.',
  'android.settings.voice.ask': 'Um hier zu zeigen, wie laut du bist, braucht Schatter das Mikrofon.',
  'android.settings.voice.refused':
    'Android fragt nicht mehr nach dem Mikrofon. Du kannst es in den Einstellungen des Telefons unter „Berechtigungen“ erlauben.',
  'android.settings.voice.allow': 'Mikrofon erlauben',
  'android.settings.voice.noMic': 'Das Mikrofon lässt sich gerade nicht nutzen. Vielleicht verwendet es eine andere App.',
  'android.settings.messages.notify': 'Mich über neue Nachrichten benachrichtigen',
  'android.settings.messages.denied':
    'Android lässt Schatter keine Benachrichtigungen zeigen. Du kannst sie in den Einstellungen des Telefons erlauben.',
  'android.settings.messages.which': 'Welche Nachrichten zählen',
  'android.settings.messages.whichHint': 'Alle, nur Erwähnungen oder keine: gewählt wird pro Server und pro Kanal.',
  'android.settings.about.version': 'Schatter für Android <mono>{version}</mono>, Build <mono>{build}</mono>',
  'android.settings.about.notices': 'Lizenzen',
  'android.settings.about.noticesHint': 'Software anderer in dieser App',
  'android.settings.about.changesHint':
    'Was sich an Schatter geändert hat, das Neueste zuerst. Nicht alles davon betrifft diese App: Spiele etwa werden am Computer gespielt.',
  'android.settings.about.included': 'Diese App',
  'android.settings.about.folded': 'Zugeklappt',
  'android.settings.about.unfolded': 'Aufgeklappt',
};
export default de;
