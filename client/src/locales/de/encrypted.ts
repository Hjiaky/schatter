import type en from '../en/encrypted';

const de: Record<keyof typeof en, string> = {
  // Making one.
  'encrypted.make': 'Verschlüsselt',
  'encrypted.makeWhy':
    'Was hier geschrieben wird, wird auf euren Geräten verschlossen. Wer diesen Server betreibt, sieht Name und Thema des Kanals, wer darin ist und wer wann schreibt, aber nicht was. Das lässt sich für diesen Kanal nie wieder ausschalten.',
  'encrypted.makePrice':
    'Neue sehen nichts aus der Zeit vor ihnen, der Server kann hier nicht suchen, und wenn alle ihre Geräte verlieren, ist das Geschriebene endgültig weg.',
  'encrypted.makeNotYet':
    'Noch nicht dabei: Dateien, Spiele und Anrufe. Im Browser ist weg, was du lesen konntest, sobald sein Speicher gelöscht wird; die Apps behalten es.',
  'encrypted.makeThen': 'Zuerst bist nur du darin. Die anderen lässt du danach ein.',
  'encrypted.trial': 'Erprobung',
  'encrypted.trialWhy': 'Noch hat niemand von außen diese Verschlüsselung geprüft. Verlass dich nicht darauf, wo viel davon abhängt.',
  'encrypted.lock': 'Verschlüsselter Kanal',
  'encrypted.letPeopleIn': 'Andere einlassen',

  // Where it cannot be, and why.
  'encrypted.cannot':
    'Verschlüsselte Kanäle gehen hier nicht auf: Diesem Browser fehlt etwas, das sie brauchen, oder der Server wird nicht über HTTPS erreicht. Alles andere geht wie sonst.',
  'encrypted.cannotStore':
    'Verschlüsselte Kanäle gehen hier nicht auf: Dieser Browser ließ nichts speichern. Schaff etwas Platz, oder erlaube dieser Seite, Daten zu behalten.',
  'encrypted.cannotEnded': 'Verschlüsselte Kanäle gehen in diesem Fenster nicht mehr. Lade es neu.',
  'encrypted.off': 'Dieser Server bedient verschlüsselte Kanäle gerade nicht. Hier lässt sich nichts lesen oder schreiben.',

  // At its beginning, and when it cannot be read.
  'encrypted.begin': 'Ab hier kannst du mitlesen.',
  'encrypted.beginBrowser':
    'Im Browser kommt diese Seite vom Server, und ihr Speicher kann gelöscht werden: Dann siehst du hier nicht mehr, was vorher geschrieben wurde. Die Apps schützen besser und behalten, was du lesen kannst.',
  'encrypted.waiting': 'Dieser Kanal wird aufgeholt…',
  'encrypted.waitingKeeper': 'Warten, bis jemand von den Hütern dieses Kanals dich wieder einlässt.',
  'encrypted.closed': 'Du bist nicht in diesem Kanal.',
  'encrypted.closedAdmin':
    'Du bist nicht in diesem Kanal und kannst ihn nicht lesen. Du siehst seinen Namen und wer auf seiner Liste steht, kannst Leute herausnehmen und ihn löschen. Einlassen kann dich nur, wer ihn hütet.',
  'encrypted.missed': 'Dieses Gerät konnte eine Zeit lang nicht folgen. Was dazwischen geschrieben wurde, bleibt hier verschlossen.',
  'encrypted.missing': 'Dieser Server führt den verschlüsselten Kanal „{name}“ nicht mehr auf, und es ist nicht zu sehen, dass ihn jemand gelöscht hat.',
  'encrypted.left': 'Der verschlüsselte Kanal „{name}“ steht dir nicht mehr offen.',
  'encrypted.missingForget': 'Vergessen',
  'encrypted.missingForgetWhy': 'Was du in „{name}“ lesen konntest, ist dann auf diesem Gerät endgültig weg, auch wenn der Server ihn wieder aufführt.',

  // A message that does not open.
  'encrypted.shut.noKey': 'Geschrieben, als dieses Gerät nicht im Kanal war.',
  'encrypted.shut.split': 'Nicht gezeigt: Der Server führt zwei Fassungen dieses Kanals, und das gehört zur anderen. Vergleicht den Code des Kanals miteinander.',
  'encrypted.shut.author': 'Nicht gezeigt: Von wem das sein soll, war damals nicht im Kanal.',
  'encrypted.shut.old': 'Nicht gezeigt: Das hat jemand später hier eingefügt, als es vorgibt.',
  'encrypted.shut.form': 'Nicht gezeigt: Das war nicht verschlüsselt.',
  'encrypted.shut.damaged': 'Diese Nachricht lässt sich nicht öffnen.',
  'encrypted.sendWait': 'Geht hinaus, sobald dieser Kanal seine Schlüssel gewechselt hat…',
  'encrypted.noFiles': 'In verschlüsselten Kanälen lassen sich noch keine Dateien senden.',
  'encrypted.noEdit': 'Dieses Gerät kann die Nachricht nicht bearbeiten: Sie wurde vor seiner Zeit geschrieben.',
  'encrypted.notNow': 'Nicht gesendet: In diesem Kanal lässt sich gerade nichts schreiben.',
  'encrypted.noKeyCame': 'Nicht gesendet: Dieser Kanal wurde mit dem Wechsel seiner Schlüssel nicht fertig.',
  'encrypted.stopped': 'Nicht gesendet: Es wäre unverschlüsselt hinausgegangen.',
  'encrypted.eph': 'Flüchtig: Nur wer gerade online ist, bekommt sie, und nichts wird gespeichert. Sie ist verschlüsselt.',
  'encrypted.before_one': '{count} Nachricht aus der Zeit, bevor dieses Gerät im Kanal war. Sie bleibt hier verschlossen.',
  'encrypted.before_other': '{count} Nachrichten aus der Zeit, bevor dieses Gerät im Kanal war. Sie bleiben hier verschlossen.',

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
  'encrypted.browserWhy': 'Der Server könnte einem Browser eine Seite geben, die weiterreicht, was sie zeigt. Dass ein Gerät kein Browser ist, sagt nur es selbst.',
  'encrypted.botWhy': 'Wer diesen Bot betreibt, liest mit.',
  'encrypted.code': 'Code des Kanals',
  'encrypted.codeWhy': 'Wer denselben Code sieht, ist im selben Kanal. Vergleicht ihn auf einem anderen Weg, lest ihn euch zum Beispiel am Telefon vor, und zur selben Zeit: Er ändert sich, sobald jemand kommt oder geht.',

  // Keepers.
  'encrypted.keeper': 'Hüter',
  'encrypted.keeperWhy': 'Hüter lassen Leute ein, und nur sie können den Kanal reparieren.',
  'encrypted.keeperMake': 'Zum Hüter machen',
  'encrypted.keeperTake': 'Nicht mehr Hüter',
  'encrypted.keeperAlone': 'Nur du hütest diesen Kanal. Ernenne noch jemanden: Ohne Hüter kann niemand eingelassen und ein kaputter Kanal nicht repariert werden.',
  'encrypted.keeperNone': 'Diesen Kanal hütet niemand mehr. Es kann niemand Neues eingelassen werden.',
  'encrypted.letIn': 'Einlassen',
  'encrypted.letInWho': 'Jemanden einlassen',
  'encrypted.listed': 'Warten darauf, eingelassen zu werden',
  'encrypted.listedWhy': 'Sie stehen auf der Liste des Servers und haben kein Gerät im Kanal: Alle ihre Geräte sind neu oder waren lange weg. Lass nur ein, wen du hier erwartest.',
  'encrypted.listedAdmin': 'Auf seiner Liste, so wie der Server sie führt',
  'encrypted.busy': 'Gerade nicht möglich: Eine andere Änderung an diesem Kanal läuft noch. Versuch es gleich noch einmal.',
  'encrypted.letInWhy': '{name} kann ab jetzt mitlesen, auf allen eigenen Geräten.',
  'encrypted.takeOut': 'Herausnehmen',
  'encrypted.takeOutWhy': '{name} behält, was bisher zu lesen war, und bekommt nichts Neues mehr.',
  'encrypted.leave': 'Verlassen',
  'encrypted.leaveWhy': 'Du kannst hier dann nichts mehr lesen, auch nicht, was bisher geschrieben wurde. Nur wer den Kanal hütet, kann dich wieder einlassen, und was du lesen konntest, kommt nicht zurück.',
  'encrypted.noDevice': '{name} hat kein Gerät, das verschlüsselte Kanäle lesen kann, und kann noch nicht eingelassen werden.',
  'encrypted.full': 'In einen verschlüsselten Kanal passen {people} Personen mit {devices} Geräten.',

  // Lines in the channel.
  'encrypted.line.letIn': '{name} hat {who} eingelassen',
  'encrypted.line.takenOut': '{who} ist nicht mehr in diesem Kanal',
  'encrypted.line.device': '{name} benutzt ein neues Gerät ({kind})',
  'encrypted.line.deviceGone': 'Ein Gerät von {name} wurde entfernt ({kind})',
  'encrypted.line.keeper': '{name} hat {who} zum Hüter gemacht',
  'encrypted.line.keeperGone': '{who} hütet den Kanal nicht mehr',
  'encrypted.line.restarted': '{name} hat die Verschlüsselung dieses Kanals neu begonnen',

  // What went wrong.
  'encrypted.strangers': 'Der Server hat nicht mehr, was hier geschah, während dieses Gerät weg war. Neu seitdem: {names}. Sieh nach, ob das stimmt, bevor du schreibst.',
  'encrypted.strangersFine': 'Das stimmt',
  'encrypted.broken.setBack': 'Der Server wurde auf einen früheren Stand zurückgesetzt. Hier lässt sich nichts schreiben, bis jemand von den Hütern den Kanal repariert.',
  'encrypted.broken.rules': 'Der Server hat eine Änderung weitergereicht, die niemand machen darf. Hier wird nichts geschrieben, bis jemand von den Hütern den Kanal repariert.',
  'encrypted.broken.split': 'Was der Server von diesem Kanal zeigt, passt nicht zu dem, was darin geschah. Hier wird nichts geschrieben, bis jemand von den Hütern ihn repariert.',
  'encrypted.broken.full': 'Dieser Kanal hat seine Schlüssel für dieses Gerät zu oft gewechselt. Was du hast, bleibt lesbar; macht einen neuen Kanal.',
  'encrypted.bad': 'Ein Gerät von {name} verlor bei einer Änderung von {who} den Anschluss und kommt von selbst wieder herein.',
  'encrypted.badNobody': 'Ein Gerät von {name} verlor bei einer Änderung an diesem Kanal den Anschluss und kommt von selbst wieder herein.',
  'encrypted.repair': 'Kanal reparieren',
  'encrypted.repairWhy':
    'Er bekommt neue Schlüssel, und die Personen unten werden wieder eingelassen. Sieh nach, wer zuletzt entfernt wurde: Nach dem Einspielen einer Sicherung kann der Server sie wieder auf seiner Liste haben. Was bisher zu lesen war, bleibt lesbar.',
  'encrypted.repairWithout': '{name} weglassen',

  // One's own devices.
  'encrypted.own': 'Deine Geräte',
  'encrypted.ownWhy': 'Jede App und jeder Browser, mit dem du hier bist, ist ein eigenes Gerät. Höchstens {count}.',
  'encrypted.ownThis': 'Dieses Gerät',
  'encrypted.ownSeen': 'Zuletzt verbunden am {date}',
  'encrypted.ownSince': 'Seit {date}',
  'encrypted.ownNew': 'Ein neues Gerät benutzt deine Identität: {kind}',
  'encrypted.ownNewWhy': 'Warst du das nicht, hat jemand deine Identitätsdatei. Mach eine neue Identität, und lass die alte von einem Hüter herausnehmen.',
  'encrypted.ownRemove': 'Gerät entfernen',
  'encrypted.ownRemoveWhy':
    'Für ein Gerät, das du nicht mehr benutzt. Gegen Diebstahl hilft es nicht: Jedes Gerät trägt deine Identität und kann damit wiederkommen. Dann brauchst du eine neue Identität.',
  'encrypted.ownGone': 'Du hast dieses Gerät von einem anderen aus entfernt. Was es lesen konnte, bleibt, und Neues bekommt es nicht.',
  'encrypted.ownAgain': 'Dieses Gerät wieder benutzen',
  'encrypted.ownFull': 'Du hast hier {count} Geräte, mehr gehen nicht. Entferne eins, das du nicht mehr benutzt.',
};

export default de;
