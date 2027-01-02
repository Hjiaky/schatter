import type en from '../en/encrypted';

const de: Record<keyof typeof en, string> = {
  // Making one.
  'encrypted.make': 'Verschlüsselt',
  'encrypted.makeWhy':
    'Was ihr hier schreibt, wird schon auf euren Geräten verschlüsselt. Wer diesen Server betreibt, sieht Name und Thema des Kanals, wer darin ist und wer wann schreibt, aber nicht was. Das lässt sich für diesen Kanal nie wieder ausschalten.',
  'encrypted.makePrice':
    'Wer neu dazukommt, sieht nichts von vorher, und der Server kann hier nicht suchen. Verlieren alle ihre Geräte, ist das Geschriebene endgültig weg.',
  'encrypted.makeNotYet':
    'Noch nicht möglich: Dateien, Spiele und Anrufe. Wird der Speicher deines Browsers gelöscht, ist weg, was du lesen konntest; die Apps behalten es.',
  'encrypted.makeThen': 'Zuerst bist nur du im Kanal. Die anderen fügst du danach hinzu.',
  'encrypted.trial': 'Testphase',
  'encrypted.trialWhy': 'Diese Verschlüsselung hat noch niemand von außen geprüft. Verlass dich nicht darauf, wenn viel davon abhängt.',
  'encrypted.lock': 'Verschlüsselter Kanal',
  'encrypted.letPeopleIn': 'Andere hinzufügen',

  // Where it cannot be, and why.
  'encrypted.cannot':
    'Verschlüsselte Kanäle funktionieren hier nicht: Diesem Browser fehlt etwas, das sie brauchen, oder der Server wird nicht über HTTPS erreicht. Alles andere geht wie sonst.',
  'encrypted.cannotStore':
    'Verschlüsselte Kanäle funktionieren hier nicht: Dieser Browser konnte nichts speichern. Schaff etwas Platz, oder erlaube dieser Seite, Daten zu speichern.',
  'encrypted.cannotEnded': 'Verschlüsselte Kanäle funktionieren in diesem Fenster nicht mehr. Lade es neu.',
  'encrypted.off': 'Verschlüsselte Kanäle sind auf diesem Server gerade nicht verfügbar. Hier lässt sich nichts lesen oder schreiben.',

  // At its beginning, and when it cannot be read.
  'encrypted.begin': 'Ab hier kannst du mitlesen.',
  'encrypted.beginBrowser':
    'Im Browser kommt diese Seite vom Server, und ihr Speicher kann gelöscht werden. Dann siehst du hier nicht mehr, was vorher geschrieben wurde. Die Apps schützen besser und behalten, was du lesen kannst.',
  'encrypted.waiting': 'Der Kanal wird aktualisiert…',
  'encrypted.waitingKeeper': 'Du musst warten, bis ein Verwalter dieses Kanals dich wieder hinzufügt.',
  'encrypted.closed': 'Du bist nicht in diesem Kanal.',
  'encrypted.closedAdmin':
    'Du bist nicht in diesem Kanal und kannst ihn nicht lesen. Als Admin siehst du seinen Namen und seine Liste, kannst Leute entfernen und ihn löschen. Hinzufügen kann dich nur ein Verwalter dieses Kanals.',
  'encrypted.missed': 'Dieses Gerät war eine Zeit lang nicht auf dem neuesten Stand. Was in dieser Zeit geschrieben wurde, lässt sich hier nicht lesen.',
  'encrypted.missing': 'Der verschlüsselte Kanal „{name}“ steht nicht mehr auf diesem Server, und es ist nicht zu erkennen, dass ihn jemand gelöscht hat.',
  'encrypted.left': 'Du hast keinen Zugang mehr zum verschlüsselten Kanal „{name}“.',
  'encrypted.missingForget': 'Vergessen',
  'encrypted.missingForgetWhy': 'Was du in „{name}“ lesen konntest, ist dann auf diesem Gerät endgültig weg, auch wenn der Kanal auf dem Server wieder auftaucht.',

  // A message that does not open.
  'encrypted.shut.noKey': 'Geschrieben, als dieses Gerät nicht im Kanal war.',
  'encrypted.shut.split': 'Nicht gezeigt: Auf dem Server gibt es zwei Fassungen dieses Kanals, und das gehört zur anderen. Vergleicht miteinander den Code des Kanals.',
  'encrypted.shut.author': 'Nicht gezeigt: Die Person, von der das stammen soll, war damals nicht im Kanal.',
  'encrypted.shut.old': 'Nicht gezeigt: Das wurde später eingefügt, als es vorgibt.',
  'encrypted.shut.form': 'Nicht gezeigt: Das war nicht verschlüsselt.',
  'encrypted.shut.damaged': 'Diese Nachricht lässt sich nicht öffnen.',
  'encrypted.sendWait': 'Wird gesendet, sobald dieser Kanal neue Schlüssel hat…',
  'encrypted.noFiles': 'In verschlüsselten Kanälen kannst du noch keine Dateien senden.',
  'encrypted.noEdit': 'Auf diesem Gerät kannst du die Nachricht nicht bearbeiten: Sie ist älter als das Gerät in diesem Kanal.',
  'encrypted.notNow': 'Nicht gesendet: In diesem Kanal kann gerade nichts geschrieben werden.',
  'encrypted.noKeyCame': 'Nicht gesendet: Dieser Kanal hat seine neuen Schlüssel nicht rechtzeitig bekommen.',
  'encrypted.stopped': 'Nicht gesendet: Es wäre unverschlüsselt verschickt worden.',
  'encrypted.eph': 'Flüchtig: Nur wer gerade online ist, bekommt die Nachricht, und nichts wird gespeichert. Sie ist verschlüsselt.',
  'encrypted.before_one': '{count} Nachricht aus der Zeit, bevor dieses Gerät im Kanal war. Sie lässt sich hier nicht lesen.',
  'encrypted.before_other': '{count} Nachrichten aus der Zeit, bevor dieses Gerät im Kanal war. Sie lassen sich hier nicht lesen.',

  // Who can read this.
  'encrypted.readers': 'Wer das lesen kann',
  'encrypted.readersWhy': 'Diese Personen können mitlesen, mit den genannten Geräten. Die Liste kommt aus dem Kanal selbst, Namen und Bilder kommen vom Server.',
  'encrypted.devices_one': '{count} Gerät',
  'encrypted.devices_other': '{count} Geräte',
  'encrypted.kind.web': 'Browser',
  'encrypted.kind.desktop': 'Desktop-App',
  'encrypted.kind.native': 'Native App',
  'encrypted.kind.android': 'Android',
  'encrypted.kind.bot': 'Bot',
  'encrypted.browserWhy': 'Der Server könnte einem Browser eine Seite schicken, die den Inhalt weitergibt. Ob ein Gerät ein Browser ist, sagt es selbst; prüfen lässt sich das nicht.',
  'encrypted.botWhy': 'Wer diesen Bot betreibt, liest mit.',
  'encrypted.code': 'Code des Kanals',
  'encrypted.codeWhy': 'Wer denselben Code sieht, ist im selben Kanal. Vergleicht ihn zur selben Zeit und auf einem anderen Weg, zum Beispiel am Telefon: Er ändert sich, sobald jemand kommt oder geht.',

  // Managers.
  'encrypted.keeper': 'Verwalter',
  'encrypted.keeperWhy': 'Nur Verwalter dieses Kanals können Leute hinzufügen und ihn reparieren. Sie verwalten nur diesen Kanal; eine Rolle auf dem Server ist das nicht.',
  'encrypted.keeperMake': 'Zum Verwalter machen',
  'encrypted.keeperTake': 'Nicht mehr Verwalter',
  'encrypted.keeperAlone': 'Nur du verwaltest diesen Kanal. Mach noch jemanden zum Verwalter, damit es auch ohne dich weitergeht.',
  'encrypted.keeperNone': 'Dieser Kanal hat keinen Verwalter mehr. Es kann niemand Neues hinzugefügt werden.',
  'encrypted.letIn': 'Hinzufügen',
  'encrypted.letInWho': 'Jemanden hinzufügen',
  'encrypted.listed': 'Warten darauf, hinzugefügt zu werden',
  'encrypted.listedWhy': 'Sie stehen auf der Liste des Servers, haben aber kein Gerät im Kanal: Alle ihre Geräte sind neu oder waren lange weg. Füge nur hinzu, wen du hier erwartest.',
  'encrypted.listedAdmin': 'Auf der Liste des Servers für diesen Kanal',
  'encrypted.busy': 'Das geht gerade nicht: Eine andere Änderung an diesem Kanal läuft noch. Versuch es gleich noch einmal.',
  'encrypted.letInWhy': '{name} kann ab jetzt mitlesen, auf allen eigenen Geräten.',
  'encrypted.takeOut': 'Entfernen',
  'encrypted.takeOutWhy': '{name} kann weiter lesen, was bisher geschrieben wurde, aber nichts Neues mehr.',
  'encrypted.leave': 'Verlassen',
  'encrypted.leaveWhy': 'Du kannst hier dann nichts mehr lesen, auch nicht, was bisher geschrieben wurde. Nur ein Verwalter dieses Kanals kann dich wieder hinzufügen, und das Alte siehst du auch dann nicht mehr.',
  'encrypted.noDevice': '{name} hat kein Gerät, das verschlüsselte Kanäle lesen kann, und kann noch nicht hinzugefügt werden.',
  'encrypted.full': 'In einen verschlüsselten Kanal passen {people} Personen mit {devices} Geräten.',

  // Lines in the channel.
  'encrypted.line.letIn': '{name} hat {who} hinzugefügt',
  'encrypted.line.takenOut': '{who} ist nicht mehr in diesem Kanal',
  'encrypted.line.device': '{name} benutzt ein neues Gerät ({kind})',
  'encrypted.line.deviceGone': 'Ein Gerät von {name} wurde entfernt ({kind})',
  'encrypted.line.keeper': '{name} hat {who} zum Verwalter gemacht',
  'encrypted.line.keeperGone': '{who} verwaltet diesen Kanal nicht mehr',
  'encrypted.line.restarted': '{name} hat die Verschlüsselung dieses Kanals neu gestartet',

  // What went wrong.
  'encrypted.strangers': 'Der Server weiß nicht mehr, was hier passiert ist, während dieses Gerät weg war. Neu seitdem: {names}. Prüf, ob das stimmt, bevor du schreibst.',
  'encrypted.strangersFine': 'Das stimmt',
  'encrypted.broken.setBack': 'Der Server wurde auf einen früheren Stand zurückgesetzt. Hier kann niemand schreiben, bis ein Verwalter den Kanal repariert.',
  'encrypted.broken.rules': 'Der Server hat eine unerlaubte Änderung weitergegeben. Hier kann niemand schreiben, bis ein Verwalter den Kanal repariert.',
  'encrypted.broken.split': 'Was der Server von diesem Kanal zeigt, passt nicht zu dem, was darin passiert ist. Hier kann niemand schreiben, bis ein Verwalter ihn repariert.',
  'encrypted.broken.full': 'Dieser Kanal hat seine Schlüssel für dieses Gerät zu oft gewechselt. Was du hast, kannst du weiter lesen. Legt einen neuen Kanal an.',
  'encrypted.bad': 'Ein Gerät von {name} konnte einer Änderung von {who} nicht folgen und verbindet sich von selbst neu.',
  'encrypted.badNobody': 'Ein Gerät von {name} konnte einer Änderung an diesem Kanal nicht folgen und verbindet sich von selbst neu.',
  'encrypted.repair': 'Kanal reparieren',
  'encrypted.repairWhy':
    'Der Kanal bekommt neue Schlüssel, und die Personen unten werden wieder hinzugefügt. Prüf, wer zuletzt entfernt wurde: Nach dem Einspielen einer Sicherung können diese Personen wieder auf der Liste des Servers stehen. Was bisher zu lesen war, bleibt lesbar.',
  'encrypted.repairWithout': '{name} weglassen',

  // One's own devices.
  'encrypted.own': 'Deine Geräte',
  'encrypted.ownWhy': 'Jede App und jeder Browser, mit dem du hier bist, zählt als eigenes Gerät. Höchstens {count} sind möglich.',
  'encrypted.ownThis': 'Dieses Gerät',
  'encrypted.ownSeen': 'Zuletzt verbunden am {date}',
  'encrypted.ownSince': 'Seit {date}',
  'encrypted.ownNew': 'Ein neues Gerät benutzt deine Identität: {kind}',
  'encrypted.ownNewWhy': 'Wenn du das nicht warst, hat jemand deine Identitätsdatei. Mach eine neue Identität, und lass die alte von einem Verwalter des Kanals entfernen.',
  'encrypted.ownRemove': 'Gerät entfernen',
  'encrypted.ownRemoveWhy':
    'Für ein Gerät, das du nicht mehr benutzt. Gegen Diebstahl hilft es nicht: Jedes Gerät trägt deine Identität und kann damit wiederkommen. Dann brauchst du eine neue Identität.',
  'encrypted.ownGone': 'Du hast dieses Gerät von einem anderen aus entfernt. Was es lesen konnte, bleibt lesbar; Neues bekommt es nicht.',
  'encrypted.copied': 'Dieses Gerät wird noch an anderer Stelle benutzt, vielleicht durch ein Backup oder eine Kopie, und hat deshalb hier aufgehört. Was du lesen konntest, bleibt lesbar; Neues kommt nicht an.',
  'encrypted.ownAgain': 'Dieses Gerät wieder benutzen',
  'encrypted.ownFull': 'Du hast hier {count} Geräte, mehr sind nicht möglich. Entferne eins, das du nicht mehr benutzt.',
};

export default de;
