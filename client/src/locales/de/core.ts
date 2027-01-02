import type en from '../en/core';

const de: Record<keyof typeof en, string> = {
  // The connection to a server
  'core.conn.httpsOnly': 'Diese Seite wird über HTTPS ausgeliefert und kann sich ohne HTTPS nicht mit einem Server verbinden.',
  'core.conn.httpsOnlyApp': 'Die App verbindet sich ohne HTTPS nur mit diesem Computer oder einem eigenen Netz. Dieser Server braucht eine Adresse, die mit https:// beginnt.',
  'core.conn.badAddress': 'Die Serveradresse ist ungültig.',
  'core.conn.unreachable': '{name} ist nicht erreichbar. Alle paar Minuten wird es erneut versucht. Wenn es so bleibt, prüfe die Adresse.',
  'core.conn.lostMessage': 'Die Verbindung ist abgebrochen, bevor der Server diese Nachricht bestätigt hat.',
  'core.conn.inviteInvalid': 'Diese Einladung ist nicht (mehr) gültig.',
  'core.conn.inviteOnly': 'Dieser Server ist nur mit Einladung zugänglich.',
  'core.conn.rejectedLogin': 'Der Server hat die Anmeldung abgelehnt.',
  'core.conn.protocolVersion': 'Dieser Server spricht Protokoll v{server}, dieser Client braucht v{client}.',
  'core.conn.serverProof': 'Der Server konnte seine Identität nicht nachweisen. Es wird keine Verbindung hergestellt.',
  'core.conn.identityChanged':
    'Die Identität dieses Servers hat sich seit deiner letzten Verbindung geändert. Das passiert, wenn ein Server neu installiert wird, kann aber auch bedeuten, dass sich jemand als dieser Server ausgibt.',
  'core.conn.newServer':
    'Für {name} bürgt keine Zertifizierungsstelle, nur der eigene Schlüssel des Servers. Ob es der richtige ist, kannst nur du herausfinden: Frag die Person, die den Server betreibt, nach seiner ID und vergleiche. Ist es eine andere, sitzt jemand dazwischen.',
  'core.conn.newServerId': 'Server-ID: {id}',
  'core.conn.notVouched':
    'Bisher hat dieser Server mit seinem eigenen Schlüssel für sein Zertifikat gebürgt, jetzt nicht mehr. Entweder ist er hinter einen Proxy gezogen, oder jemand sitzt dazwischen und würde mitlesen. Frag die Person, die den Server betreibt, bevor du dich verbindest.',
  'core.conn.identityMismatch':
    'Dieser Server hat sich als ein Server ausgewiesen und sich danach als ein anderer bezeichnet. Kein ehrlicher Server tut das, deshalb wurde die Verbindung beendet.',
  'core.conn.notConnected': 'Keine Verbindung zum Server.',
  'core.conn.noResponse': 'Der Server hat nicht geantwortet.',
  'core.conn.brokeOff': 'Die Verbindung zum Server ist abgebrochen.',

  // Messages
  'core.msg.filesPerMsg_one': 'Eine Nachricht enthält höchstens {count} Datei.',
  'core.msg.filesPerMsg_other': 'Eine Nachricht enthält höchstens {count} Dateien.',
  'core.msg.metaTooBig': 'Zu viele Dateien oder Erwähnungen für eine Nachricht.',
  'core.msg.sendingFailed': 'Senden fehlgeschlagen.',

  // Files and uploads
  'core.file.notLoaded': 'Die Datei konnte nicht geladen werden.',
  'core.file.notChecked': 'Diese Datei ist zu groß, um sie mit dem zu vergleichen, was ihr Absender signiert hat.',
  'core.file.notSigned': 'Diese Datei ist nicht die, die ihr Absender signiert hat.',
  'core.file.empty': 'Diese Datei ist leer.',
  'core.file.notAccepted': 'Der Server hat die Datei nicht angenommen.',
  'core.file.disagree': 'Der Server und dieser Client sind sich über den Upload nicht einig.',
  'core.file.interrupted': 'Das Hochladen wurde unterbrochen. Versuch es erneut.',
  'core.file.damaged': 'Die Datei wurde unterwegs beschädigt oder ist nicht die angekündigte. Versuch es erneut.',
  'core.file.refusedStatus': 'Der Server hat das Hochladen abgelehnt ({status}).',
  'core.file.noUploads': 'Dieser Server erlaubt kein Hochladen.',
  'core.file.tooLarge': 'Diese Datei ist größer als die {limit} MB, die dieser Server annimmt.',

  // Pictures
  'core.picture.type': 'Ein Bild ist eine PNG-, JPEG- oder GIF-Datei.',
  'core.picture.unreadableFile': 'Diese Datei ist kein Bild, das der Browser lesen kann.',
  'core.picture.gifSize': 'Ein GIF darf höchstens {pixels} Pixel breit und hoch sein.',
  'core.picture.notPrepared': 'Das Bild konnte nicht aufbereitet werden.',
  'core.picture.tooLarge': 'Das Bild ist zu groß: höchstens {size} KB.',
  'core.picture.notRead': 'Das Bild konnte nicht gelesen werden.',
  'core.card.gifShape':
    'Ein GIF wird gesendet, wie es ist, und muss deshalb von sich aus passen: höchstens {width} mal {height} Pixel und zwei- bis viermal so breit wie hoch.',
  'core.card.shape': 'Dieses Bild ist zu klein, um ein breites Band daraus zu machen.',

  // Identity files
  'core.identity.notFile': 'Das ist keine Schatter-Identitätsdatei.',
  'core.identity.damaged': 'Die Identitätsdatei ist beschädigt.',
  'core.identity.newer': 'Diese Identitätsdatei stammt aus einer neueren Version von Schatter. Aktualisiere diese hier, um sie zu lesen.',
  'core.identity.elsewhere':
    'Diese Datei lässt sich nur auf dem Computer öffnen, auf dem sie entstanden ist: Ihr Schlüssel liegt im Schlüsselbund dort. Exportiere die Identität dort und importiere die neue Datei hier.',
  'core.identity.wrongPassword': 'Dieses Passwort öffnet die Datei nicht.',
  'core.identity.passwordShort': 'Ein Passwort braucht mindestens 8 Zeichen.',
  'core.identity.passwordLong': 'Ein Passwort darf höchstens 256 Zeichen haben.',
  'core.identity.memory': 'Hier ist nicht genug Speicher frei, um die Datei zu öffnen.',

  // The identity is sealed with the system's keyring, and that does not open it
  'core.keyring.title': 'Deine Identität ist verschlossen',
  'core.keyring.whose': '„{name}“, Schlüssel {key}',
  'core.keyring.locked':
    'Ihr Schlüssel ist mit dem Schlüsselbund dieses Systems versiegelt, und der ist gesperrt. Fragt das System nach seinem Passwort, gib es dort ein.',
  'core.keyring.late':
    'Ihr Schlüssel ist mit dem Schlüsselbund dieses Systems versiegelt, und der hat noch nicht geantwortet. Fragt das System nach einem Passwort, gib es dort ein.',
  'core.keyring.none':
    'Ihr Schlüssel ist mit dem Schlüsselbund dieses Systems versiegelt, und es antwortet keiner. Vielleicht läuft er noch nicht, oder du bist als jemand anderes angemeldet als beim Versiegeln.',
  'core.keyring.wrong':
    'Ihr Schlüssel ist mit dem Schlüsselbund dieses Systems versiegelt, und darin fehlt, was ihn öffnet. Das kommt vor, wenn der Schlüsselbund zurückgesetzt wurde oder die Dateien von einem anderen Computer stammen.',
  'core.keyring.kept': 'Es wurde nichts verändert: Die versiegelte Identität ist noch da.',
  'core.keyring.file': 'Eine exportierte Datei verwenden…',
  'core.keyring.fresh': 'Als jemand Neues beginnen…',
  'core.keyring.freshAsk':
    'Für jeden Server ist die neue Identität eine andere Person: Du bist dort kein Mitglied, und manche verlangen eine Einladung. Die versiegelte Identität wird beiseitegelegt, nicht gelöscht.',
  'core.keyring.notKept': 'Das ließ sich hier nicht speichern, deshalb wurde nichts verändert.',
  'core.keyring.offerTitle': 'Künftig ohne dieses Passwort starten?',
  'core.keyring.offer': 'Der Schlüsselbund dieses Systems wollte ein Passwort, bevor Schatter deine Identität öffnen konnte. Das muss nicht sein.',
  'core.keyring.freshGo': 'Als jemand Neues beginnen',
  'core.view.failed': 'Dieser Teil konnte nicht angezeigt werden: Der Server hat etwas geschickt, aus dem er sich nicht zeichnen lässt.',
  'core.view.again': 'Erneut versuchen',
  'core.identity.setAsideTitle': 'Deine gespeicherte Identität konnte nicht gelesen werden',
  'core.identity.held':
    'Hier liegt eine Identität, die nicht gelesen werden konnte, und es ist kein Platz, sie beiseitezulegen. Deshalb bleibt sie, wie sie ist, und du bist nur jemand Neues, bis du Schatter schließt: Davon wird nichts gespeichert. Wenn du deine Identität exportiert hast, schaffe Platz und importiere die Datei in den Einstellungen.',
  'core.identity.unkeptTitle': 'Nur bis du Schatter schließt',
  'core.identity.session':
    'Dieser Browser lässt Schatter nichts speichern. Wer du hier bist, ist weg, sobald du diese Seite schließt oder neu lädst, außer du exportierst deine Identität in den Einstellungen.',
  'core.identity.nameUnkept': 'Für deinen neuen Namen ist kein Platz mehr im Speicher. Nach dem nächsten Start hast du wieder den alten.',
  'core.start.failed': 'Schatter konnte nicht starten. Deine Identität ist noch gespeichert, wie sie war.',
  'core.identity.setAside':
    'Dieser Browser hatte eine Identität gespeichert, die sich nicht lesen ließ. Sie wurde unverändert unter „{key}“ im Speicher dieser Seite aufbewahrt, und an ihrer Stelle wurde eine neue erzeugt. Wenn du deine Identität exportiert hast, importiere die Datei in den Einstellungen.',

  // Names of people, channels, groups, sounds and the server
  'core.name.empty': 'Ein Name braucht mindestens ein Zeichen.',
  'core.name.long': 'Dieser Name ist zu lang: höchstens {max} Zeichen.',
  'core.name.invisible':
    'Dieser Name enthält ein Zeichen, das man nicht sieht, und das dürfen Namen nicht. Manche Emoji sind mehrere, die ein solches verbindet (eine Familie, ein Mensch bei der Arbeit), und manche Schriften verwenden sie.',

  // Days
  'core.day.today': 'Heute',
  'core.day.yesterday': 'Gestern',

  // System notifications
  'core.notify.title': '{author} in {where}',
  'core.notify.inDm': 'einer Direktnachricht · {server}',
  'core.notify.inChannel': '#{channel} · {server}',
  'core.notify.newMessage': 'Neue Nachricht',
  'core.notify.ephemeral': 'Eine flüchtige Nachricht: Öffne die App, um sie zu sehen, bevor sie verschwindet.',

  // The tab's title while it blinks for attention
  'core.attention.title': 'Neue Aktivität',

  // Adding a server
  'core.add.notAddress': 'Das sieht weder nach einer Serveradresse noch nach einem Einladungslink aus.',
  'core.add.httpsOnly': 'Diese Seite wird über HTTPS ausgeliefert und kann sich deshalb nur mit Servern verbinden, die ebenfalls HTTPS nutzen.',
  'core.add.httpsOnlyApp': 'Die App verbindet sich ohne HTTPS nur mit diesem Computer oder einem eigenen Netz. Nimm eine Adresse, die mit https:// beginnt.',

  // Who an access list entry stands for
  'core.acl.deletedGroup': 'eine gelöschte Gruppe',
  'core.acl.everyone': 'Alle',
  'core.acl.guestsUp': 'Alle, auch Gäste',
  'core.acl.membersUp': 'Mitglieder und höher',
  'core.guest.refused': 'Das geht hier nicht als Gast. Ein Moderator kann dich zum Mitglied machen.',
  'core.acl.modsUp': 'Moderatoren und höher',
  'core.acl.admins': 'Admins',
  'core.acl.owner': 'Der Besitzer',

  // The desktop app's tray: its menu, its tooltip after "Schatter: ", and its note on first closing
  'core.desktop.show': 'Anzeigen',
  'core.desktop.mute': 'Stummschalten',
  'core.desktop.deafen': 'Ton ausschalten',
  'core.desktop.leave': 'Sprachkanal verlassen',
  'core.desktop.quit': 'Beenden',
  'core.desktop.off': 'nicht im Sprachkanal',
  'core.desktop.live': 'im Sprachkanal',
  'core.desktop.muted': 'stumm',
  'core.desktop.deaf': 'Ton aus',
  'core.desktop.camera': 'Kamera an',
  'core.desktop.screen': 'Bildschirm geteilt',
  'core.desktop.both': 'Kamera und Bildschirm an',
  'core.desktop.tray': 'Schatter läuft im Infobereich weiter. Beenden kannst du es über das Menü dort.',
};

export default de;
