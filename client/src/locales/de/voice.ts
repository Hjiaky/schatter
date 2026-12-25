import type en from '../en/voice';

const de: Record<keyof typeof en, string> = {
  'voice.stage.label': 'Geteilte Bildschirme',
  'voice.people.label': 'Leute in {name}',
  'voice.people.none': 'Niemand ist in {name}.',
  'voice.people.join': 'Sprachkanal beitreten',

  'voice.tile.waiting': 'Warte auf den Bildschirm',
  'voice.tile.volume': 'Lautstärke des Bildschirms von {name}: {percent} %',
  'voice.tile.percent': '{percent} %',
  'voice.tile.unmuteLabel': 'Ton des Bildschirms von {name} einschalten',
  'voice.tile.muteLabel': 'Ton des Bildschirms von {name} ausschalten',
  'voice.tile.unmute': 'Ton einschalten',
  'voice.tile.mute': 'Ton ausschalten',
  'voice.tile.allFull': 'Alle Bildschirme im Vollbild',
  'voice.tile.leaveFull': 'Vollbild verlassen',
  'voice.tile.fullScreen': 'Vollbild',
  'voice.tile.apart': 'In eigenem Fenster zeigen',
  'voice.tile.back': 'Zurück in die App',
  'voice.tile.apartRefused': 'Es ließ sich kein Fenster öffnen. Erlaube Pop-ups für diese Seite.',
  'voice.tile.stopWatchingLabel': 'Bildschirm von {name} nicht mehr ansehen',
  'voice.tile.stopWatching': 'Nicht mehr ansehen',

  'voice.preview.openLabel': 'Dein geteilter Bildschirm. Größer öffnen',
  'voice.preview.open': 'Größer öffnen',
  'voice.preview.title': 'Dein geteilter Bildschirm',

  'voice.title.showing': '{name} zeigt: {title}',
  'voice.title.short': 'zeigt: {title}',
  'voice.title.label': 'Was du zeigst',
  'voice.title.placeholder': 'Ein Titel, etwa der Name des Spiels',
  'voice.title.hint': 'Alle, die diesen Kanal sehen, lesen diesen Titel, und der Server auch.',
  'voice.title.remove': 'Titel entfernen',

  'voice.sound.tip': 'Zuschauer hören diese Programme zusammen mit dem Bild. Deine Stimme wird wie immer gesendet und ist nicht Teil davon.',
  'voice.sound.label': 'Mit Ton von',
  'voice.sound.every': 'Jedes Programm',
  'voice.sound.notPlaying': 'gerade ohne Ton',
  'voice.sound.empty': 'Gerade ist nichts zu hören. Ein Programm erscheint hier, sobald es einen Ton abspielt.',

  'voice.closed.moved': 'Die Sprachverbindung wurde von einem deiner anderen Geräte übernommen.',
  'voice.closed.channelDeleted': 'Der Sprachkanal wurde gelöscht.',
  'voice.closed.kicked': 'Ein Moderator hat deine Sprachverbindung getrennt.',
  'voice.closed.timedOut': 'Du hast eine Auszeit und kannst in keinem Sprachkanal sein.',
  'voice.closed.noAccess': 'Du hast keinen Zugang mehr zu diesem Sprachkanal.',
  'voice.closed.gaveUp': 'Sprachverbindung beendet: {server} ist nicht mehr verbunden.',

  'voice.media.denied': 'Der Zugriff auf das Mikrofon wurde verweigert. Erlaube ihn in deinem Browser, um zu sprechen.',
  'voice.media.noDevice': 'Kein Mikrofon gefunden.',
  'voice.media.inUse': 'Das Mikrofon wird gerade von einer anderen Anwendung benutzt.',
  'voice.media.other': 'Der Sprachchat konnte nicht gestartet werden. Versuche es noch einmal oder lade die Seite neu.',

  'voice.err.notConnected': 'Der Server ist nicht verbunden. Tritt noch einmal bei, sobald er wieder da ist.',
  'voice.err.connectFailed':
    'Die Sprachverbindung kam nicht zustande, obwohl Text funktioniert. Etwas zwischen dir und dem Server blockiert sie: Versuche es in einem anderen Netzwerk oder wende dich an die Person, die den Server betreibt.',
  'voice.err.setup': 'Die Sprachverbindung konnte nicht aufgebaut werden. Tritt noch einmal bei oder lade die Seite neu.',
  'voice.err.lost': 'Die Sprachverbindung ist abgebrochen. Prüfe dein Netzwerk und tritt noch einmal bei.',
  'voice.err.afresh': 'Die Sprachverbindung musste neu beginnen und kam nicht wieder. Tritt noch einmal bei.',
  'voice.err.server': 'Ein Fehler auf dem Server hat den Sprachchat beendet. Tritt noch einmal bei.',
  'voice.err.ended': 'Der Server hat die Sprachverbindung beendet. Tritt noch einmal bei.',

  'voice.unsupported.browser': 'Dieser Browser unterstützt keinen Sprachchat.',
  'voice.unsupported.secure': 'Der Sprachchat braucht eine sichere Verbindung. Öffne diesen Server über HTTPS (oder über localhost), um das Mikrofon zu nutzen.',

  'voice.mic.lost': 'Das Mikrofon ist weg. Die Sprache nimmt jetzt das, das das System hat.',
  'voice.mic.back': 'Das gewählte Mikrofon ist wieder da.',
  'voice.share.failed': 'Der Bildschirm konnte nicht geteilt werden.',
  'voice.share.noSound': 'Ohne Ton geteilt: Dieses System kann das Gespräch nicht aus dem Ton heraushalten.',
  'voice.share.detail': '{width} × {height} bei {fps} fps, {mbit} Mbit/s, {codec}.',
  'voice.share.detailGpu': '{width} × {height} bei {fps} fps, {mbit} Mbit/s, {codec}, kodiert von der Grafikkarte.',
  'voice.share.detailCpu': '{width} × {height} bei {fps} fps, {mbit} Mbit/s, {codec}, kodiert vom Prozessor.',
  'voice.share.limitCpu': 'Mehr schafft der Prozessor nicht.',
  'voice.share.limitBandwidth': 'Mehr gibt die Verbindung nicht her.',

  'voice.soundboard.failed': 'Dieser Sound konnte nicht abgespielt werden.',
};

export default de;
