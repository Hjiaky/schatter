import type en from '../en/settings';

const de: Record<keyof typeof en, string> = {
  'settings.title': 'Einstellungen',

  'settings.tab.profile': 'Profil',
  'settings.tab.voice': 'Sprachchat',
  'settings.tab.camera': 'Kamera',
  'settings.tab.screen': 'Bildschirm',
  'settings.tab.messages': 'Nachrichten',
  'settings.tab.look': 'Aussehen',
  'settings.tab.keys': 'Tasten',
  'settings.tab.about': 'Info',

  'settings.pressKey': 'Taste drücken',
  'settings.keyName.space': 'Leertaste',
  'settings.keyName.leftCtrl': 'Strg links',
  'settings.keyName.rightCtrl': 'Strg rechts',
  'settings.keyName.leftShift': 'Umschalt links',
  'settings.keyName.rightShift': 'Umschalt rechts',
  'settings.keyName.leftAlt': 'Alt links',
  'settings.keyName.rightAlt': 'Alt rechts',
  'settings.keyName.capsLock': 'Feststelltaste',

  'settings.picture.choose': 'Bild auswählen',
  'settings.picture.hint': 'PNG, JPEG oder GIF. Name und Bild werden den Mitgliedern jedes Servers angezeigt, auf dem du bist.',
  'settings.picture.guest': 'Als Gast kannst du kein Bild hochladen. Ein Moderator kann dich zum Mitglied machen.',

  'settings.identity.title': 'Identität',
  'settings.identity.about':
    'Es gibt kein Konto und kein Passwort. Du bist ein <key>Schlüssel</key>, der auf diesem Gerät liegt und auf jedem Server derselbe ist. Um auf einem anderen Gerät dieselbe Person zu sein, exportiere ihn hier und importiere ihn dort. Wer die Datei besitzt, kann sich als du ausgeben, also bewahre sie gut auf.',
  'settings.identity.keyTip':
    'Eine lange geheime Zahl, die dieses Gerät erzeugt hat. Sie beweist jedem Server, dass du du bist. Sie verlässt dieses Gerät nur, wenn du sie exportierst.',
  'settings.identity.pubKey': 'Öffentlicher Schlüssel',
  'settings.identity.pubKeyTip':
    'Die Hälfte deines Schlüssels, die andere sehen dürfen. Server und Mitglieder erkennen dich daran; dein Name kann sich ändern, er nicht. Ihn weiterzugeben ist unbedenklich.',
  'settings.identity.export': 'In eine Datei exportieren',
  'settings.identity.import': 'Aus einer Datei importieren',
  'settings.identity.already': 'Diese Identität wird hier schon verwendet.',
  'settings.identity.unnamed': 'Ohne Namen',
  'settings.identity.replaceTitle': 'Deine Identität ersetzen?',
  'settings.identity.replaceBody':
    '„{name}“ (Schlüssel {key}) tritt hier an die Stelle von „{current}“, und jeder Server sieht den neuen Schlüssel. „{current}“ bleibt in diesem Browser, aber nur eine exportierte Datei holt sie zurück.',
  'settings.identity.replace': 'Ersetzen',
  'settings.identity.exportFirst': 'Zuerst exportieren',
  'settings.identity.neverSent': 'Eine Identitätsdatei wird nie gesendet: Sie enthält deinen Schlüssel.',
  'settings.identity.imported': 'Identität importiert. Verbindung wird als {name} neu aufgebaut.',
  'settings.identity.exportTitle': '„{name}“ exportieren',
  'settings.identity.exportBody':
    'Wer diese Datei hat, kann sich auf jedem Server als du ausgeben. Mit einem Passwort nützt ihm die Datei allein nichts.',
  'settings.identity.protect': 'Datei mit einem Passwort schützen (empfohlen)',
  'settings.identity.password': 'Passwort',
  'settings.identity.passwordAgain': 'Passwort wiederholen',
  'settings.identity.passwordDiffers': 'Die beiden Passwörter sind nicht gleich.',
  'settings.identity.passwordLost':
    'Vergisst du dieses Passwort, gibt es keinen Weg zurück: Niemand kann die Datei ohne es öffnen oder ihr ein neues geben.',
  'settings.identity.unprotected': 'Ohne Passwort ist, wer diese Datei findet, du. Bewahre sie so auf, dass nur du an sie herankommst.',
  'settings.identity.save': 'Datei speichern',
  'settings.identity.locking': 'Wird verschlossen…',
  'settings.identity.unlockTitle': 'Passwort der Datei',
  'settings.identity.unlockBody': 'Die Datei mit „{name}“ ist mit einem Passwort geschützt: dem, das beim Exportieren gewählt wurde.',
  'settings.identity.unlockLost': 'Ohne dieses Passwort kann niemand die Datei öffnen.',
  'settings.identity.unlock': 'Öffnen',
  'settings.identity.unlocking': 'Wird geöffnet…',

  // Where the desktop programs keep the key
  'settings.keyring.sealed':
    'Dein Schlüssel ist mit dem Schlüsselbund dieses Systems versiegelt. Ohne deine Anmeldung hier ist, was auf der Festplatte liegt, für niemanden zu gebrauchen.',
  'settings.keyring.next':
    'Dein Schlüssel wird mit dem Schlüsselbund dieses Systems versiegelt. Hat ihn der nächste Start so geöffnet, liegt er nicht mehr offen auf der Festplatte.',
  'settings.keyring.boot':
    'Dein Schlüssel wird mit dem Schlüsselbund dieses Systems versiegelt. Er liegt noch offen auf der Festplatte, bis dieser Computer neu gestartet wurde und der Schlüsselbund ihn wieder öffnet.',
  'settings.keyring.unsure':
    'Dieses System sagt nicht, ob es neu gestartet wurde, seit dein Schlüssel versiegelt ist. Der Schlüsselbund könnte ihn noch vergessen, deshalb liegt dein Schlüssel offen auf der Festplatte.',
  'settings.keyring.unwritten': 'Für den versiegelten Schlüssel ist kein Platz im Speicher, deshalb liegt dein Schlüssel offen auf der Festplatte.',
  'settings.keyring.none': 'Dieses System hat keinen Schlüsselbund, deshalb liegt dein Schlüssel offen auf der Festplatte.',
  'settings.keyring.locked': 'Der Schlüsselbund dieses Systems ist gesperrt, deshalb liegt dein Schlüssel offen auf der Festplatte.',
  'settings.keyring.asks':
    'Dieses System bewahrt Schlüssel in KWallet auf, das nach einem Passwort fragen kann. Von selbst mutet Schatter dir das nicht zu, deshalb liegt dein Schlüssel offen auf der Festplatte.',
  'settings.keyring.late': 'Der Schlüsselbund dieses Systems antwortet nicht, deshalb liegt dein Schlüssel offen auf der Festplatte.',
  'settings.keyring.wrong':
    'Der Schlüsselbund dieses Systems hat nicht zurückgegeben, was er bekommen hat, deshalb liegt dein Schlüssel offen auf der Festplatte.',
  'settings.keyring.off':
    'Das Versiegeln ist abgeschaltet, deshalb liegt dein Schlüssel offen auf der Festplatte: Wer an diese Festplatte kommt, kann du sein. Der Schlüsselbund dieses Systems bleibt aus dem Spiel.',
  'settings.keyring.unseal': 'Versiegeln abschalten',
  'settings.keyring.unsealTitle': 'Versiegeln abschalten?',
  'settings.keyring.unsealBody':
    'Dein Schlüssel liegt dann offen auf der Festplatte, und wer an diese Festplatte kommt, kann du sein. Dafür wartet Schatter nie wieder auf den Schlüsselbund dieses Systems oder sein Passwort. „Jetzt versiegeln“ in den Einstellungen schaltet es wieder ein.',
  'settings.keyring.backup':
    'Bewahre eine exportierte Datei woanders auf: Sie ist der einzige Weg zurück, wenn dieser Computer oder sein Schlüsselbund verloren geht.',
  'settings.keyring.seal': 'Jetzt versiegeln',

  'settings.voice.noBrowser': 'Dieser Browser unterstützt keinen Sprachchat.',
  'settings.voice.needsHttps':
    'Der Sprachchat braucht eine sichere Verbindung. Öffne diesen Server über HTTPS, um das Mikrofon zu nutzen.',
  'settings.voice.microphone': 'Mikrofon',
  'settings.voice.systemDefault': 'Systemstandard',
  'settings.voice.microphoneN': 'Mikrofon {n}',
  'settings.voice.output': 'Lautsprecher oder Kopfhörer',
  'settings.voice.outputN': 'Lautsprecher {n}',
  'settings.voice.othersHearMe': 'Andere hören mich',
  'settings.voice.vad': 'Wenn ich spreche',
  'settings.voice.open': 'Immer',
  'settings.voice.ptt': 'Push-to-Talk',
  'settings.voice.pttHint':
    'Andere hören dich nur, solange du diese Taste gedrückt hältst. Das funktioniert, solange dieses Fenster im Vordergrund ist. In einem Textfeld schreibt eine Taste, die schreibt, nur; eine wie F8 geht auch dort.',
  'settings.voice.pttHintAlso':
    'Andere hören dich nur, solange du diese Taste gedrückt hältst. In den Textfeldern von Schatter schreibt eine Taste, die schreibt, nur; eine wie F8 geht auch dort.',
  'settings.voice.pttHintPortal': 'Andere hören dich nur, solange du diese Taste gedrückt hältst, egal welches Programm im Vordergrund ist.',
  'settings.voice.pttHintPortalOther':
    'Andere hören dich nur, solange du die Taste gedrückt hältst, die dein Desktop nimmt. Sie steht unten und wirkt, egal welches Programm im Vordergrund ist. Ist es eine andere als diese hier, wirkt diese nur in diesem Fenster.',
  'settings.voice.elsewhere': 'Auch, während ein anderes Programm im Vordergrund ist, etwa ein Spiel',
  'settings.voice.elsewhereLook':
    'Nur im Anruf und nur diese eine Taste: Schatter sieht nach, ob sie gedrückt ist, und merkt sich nichts davon. Das andere Programm bekommt die Taste weiterhin.',
  'settings.voice.elsewherePortal':
    'Im Anruf gibt dein Desktop diese eine Taste weiter und fragt dich vielleicht vorher. Andere Programme bekommen die Taste währenddessen nicht.',
  'settings.voice.elsewhereNone':
    'Dieser Desktop gibt keine Taste an ein Programm im Hintergrund weiter (unter Wayland braucht er dafür das GlobalShortcuts-Portal). Die Taste wirkt nur in diesem Fenster.',
  'settings.voice.elsewhereWrites':
    'Diese Taste schreibt: Tippst du sie im Anruf in einem anderen Programm, hören die anderen dich, solange sie gedrückt ist. Mit einer Taste wie F8 passiert das nicht.',
  'settings.voice.elsewhereWritesPortal':
    'Diese Taste schreibt: Im Anruf kannst du sie in keinem Programm mehr tippen. Mit einer Taste wie F8 passiert das nicht.',
  'settings.voice.elsewhereKey': 'Die Taste, die dein Desktop dafür nimmt: {key}',
  'settings.voice.elsewhereAsked': 'Dein Desktop wurde nach der Taste gefragt und hat noch nicht geantwortet.',
  'settings.voice.elsewhereRefused': 'Diese Taste lässt sich in anderen Programmen nicht erkennen. Nimm eine andere.',
  'settings.voice.elsewhereRefusedPortal':
    'Dein Desktop hat Schatter die Taste nicht gegeben. Um noch einmal zu fragen, schalte es aus und wieder ein, oder sieh in den Tastenkürzeln deiner Desktop-Einstellungen nach.',
  'settings.voice.openHint': 'Das Mikrofon bleibt offen: Andere hören alles, auch wenn du still bist.',
  'settings.voice.gate': 'Mikrofon öffnen ab',
  'settings.voice.gateTip':
    'Wie laut ein Geräusch sein muss, bevor andere es hören, in Dezibel: -70 ist sehr leise, -10 ist laut. Erhöhe den Wert, wenn deine Tastatur oder dein Atmen durchkommt. Senke ihn, wenn der Anfang deiner Wörter abgeschnitten wird.',
  'settings.voice.levelIdle': 'Starte den Test oder tritt einem Sprachkanal bei, um hier deinen Pegel zu sehen.',
  'settings.voice.levelVoice':
    'Sprich: Der Balken sollte über den Regler hinausgehen und die Farbe wechseln. Tippen kann auch über den Regler kommen, aber nur eine Stimme hält das Mikrofon offen.',
  'settings.voice.levelNoise':
    'Sprich: Der Balken sollte über den Regler hinausgehen. Sei still: Er sollte links davon bleiben. Dieser Browser kann eine Stimme nicht von Geräuschen unterscheiden, deshalb öffnet alles Lautere das Mikrofon.',
  'settings.voice.noGate':
    'Dieser Browser kann nicht erkennen, wann du sprichst. Das Mikrofon bleibt deshalb offen wie bei „Immer“: Andere hören alles, auch wenn du still bist.',
  'settings.voice.hold': '<term>Nach dem Sprechen offen halten</term> für <value>{seconds} s</value>',
  'settings.voice.holdTip':
    'Überbrückt die kurzen Pausen zwischen Wörtern. Länger: Das Ende eines Satzes wird nie abgeschnitten, aber andere hören nach dem Verstummen mehr von deinem Raum.',
  'settings.voice.test': 'Mikrofon testen',
  'settings.voice.stopTest': 'Test beenden',
  'settings.voice.monitor': 'Hören, was die anderen von mir hören (Kopfhörer benutzen)',
  'settings.voice.joinMuted': 'Sprachkanälen mit stummem Mikrofon beitreten',

  'settings.sound.title': 'Meinen Ton aufbereiten',
  'settings.sound.noise': 'Rauschunterdrückung',
  'settings.sound.noiseTip':
    'Entfernt gleichmäßige Hintergrundgeräusche aus deinem Mikrofon: einen Lüfter, ein Brummen, Regen. Schalte es aus, wenn deine Stimme dumpf klingt oder Musik verzerrt wird.',
  'settings.sound.echo': 'Echounterdrückung',
  'settings.sound.echoTip':
    'Verhindert, dass dein Mikrofon sendet, was deine Lautsprecher abspielen, damit die anderen sich nicht selbst hören. Mit Kopfhörern ist sie nicht nötig.',
  'settings.sound.gain': 'Automatischer Mikrofonpegel',
  'settings.sound.gainTip':
    'Dreht dein Mikrofon auf, wenn du leise bist, und herunter, wenn du laut bist, damit die anderen dich gleichmäßig laut hören.',

  'settings.tones.title': 'Töne',
  'settings.tones.toggle': 'Ton, wenn jemand beitritt, geht oder seinen Bildschirm teilt, und wenn du dein Mikrofon oder den Ton aus- oder einschaltest',
  'settings.tones.volume': 'Lautstärke dieser Töne',
  'settings.tones.hint':
    'Wie laut eine Person ist: der Regler unter ihrem Namen im Sprachkanal. Das Soundboard hat einen eigenen.',

  'settings.keys.title': 'Tasten, die in anderen Programmen wirken',
  'settings.keys.mute': 'Stummschalten',
  'settings.keys.deafen': 'Ton ausschalten',
  'settings.keys.deafenTip': 'Du hörst niemanden, und niemand hört dich.',
  'settings.keys.none': 'Keine',
  'settings.keys.taken': 'Diese Taste ist schon belegt',
  'settings.keys.unusable': 'Diese Taste kann nicht verwendet werden',
  'settings.keys.rules':
    'Sie wirken, während ein Spiel oder ein anderes Fenster im Vordergrund ist. Eine Taste braucht Strg, Alt oder <modkey>Super</modkey>, außer sie ist F1 bis F24. Nur Buchstaben, Ziffern und F-Tasten.',
  'settings.keys.superTip': 'Die Taste mit dem Windows-Zeichen; auf dem Mac Command.',

  'settings.shortcuts.voice': 'Dem ersten Sprachkanal dieses Servers beitreten oder den Sprachchat verlassen',
  'settings.shortcuts.nextVoice': 'Zum nächsten Sprachkanal wechseln',
  'settings.shortcuts.mute': 'Stummschalten an oder aus',
  'settings.shortcuts.deafen': 'Ton aus oder wieder an',
  'settings.shortcuts.gate': 'Mikrofon immer senden oder nur, wenn du sprichst',
  'settings.shortcuts.eph': 'Eine flüchtige Nachricht schreiben oder damit aufhören',
  'settings.shortcuts.share': 'Bildschirm teilen oder damit aufhören',
  'settings.shortcuts.watch': 'Den nächsten geteilten Bildschirm ansehen; siehst du alle, keinen mehr',
  'settings.shortcuts.nextChannel': 'Nächster Textkanal',
  'settings.shortcuts.nextServer': 'Nächster Server',
  'settings.shortcuts.settings': 'Einstellungen',
  'settings.shortcuts.game': 'Das unter „Spiele“ gewählte Spiel an diesem Fenster spielen oder das Spiel schließen',
  'settings.shortcuts.invite': 'Diesen Kanal zum gewählten Spiel einladen oder das Spiel schließen',
  'settings.shortcuts.joinGame': 'Der neuesten Spieleinladung hier folgen',
  'settings.shortcuts.gameSound': 'Töne des Spiels an oder aus',
  'settings.shortcuts.hint': 'Sie wirken auch, während du schreibst.',
  'settings.shortcuts.browser':
    'Im Browser sind die Tasten Alt+Umschalt und ein Buchstabe, damit der Browser seine eigenen Strg-Tasten behält; der nächste Kanal hat dort keine Taste. Die Desktop-App hat sie alle mit Strg.',
  'settings.shortcuts.ctrl': 'Strg',
  'settings.shortcuts.shift': 'Umschalt',
  'settings.shortcuts.pageDown': 'Bild ab',

  // Einstellungen → Kamera.
  'settings.camera.device': 'Kamera',
  'settings.camera.deviceN': 'Kamera {n}',
  'settings.camera.res': 'Auflösung',
  'settings.camera.resTip': 'Wie viele Punkte das Bild hat. Für ein Gesicht reichen 720p gut; mehr braucht eine schnellere Verbindung.',
  'settings.camera.fps': 'Bildrate',
  'settings.camera.fpsTip': 'Bilder pro Sekunde. 30 sind flüssig; 15 brauchen weniger.',
  'settings.camera.upTo': 'Mit dieser Wahl: bis zu {mbit} Mbit/s für alle, die dir live zusehen.',
  'settings.camera.look': 'Bild zeigen',
  'settings.camera.lookAway': 'Bild verbergen',
  'settings.camera.ask': 'Mir das Bild zeigen, bevor meine Kamera angeht',
  'settings.camera.askHint': 'Ausgeschaltet sendet der Kamera-Knopf dein Bild sofort.',

  'settings.screen.what': 'Was du teilst',
  'settings.screen.detail': 'Text und Code',
  'settings.screen.motion': 'Spiele und Videos',
  'settings.screen.hint':
    'Ist die Verbindung knapp, bleiben Text und Code scharf und können ruckeln; Spiele und Videos bleiben flüssig und werden gröber. Jede Art behält ihre eigene Bildrate.',
  'settings.screen.res': 'Auflösung',
  'settings.screen.resTip':
    'Wie viele Punkte das Bild hat. Mehr zeigt kleine Schrift klarer und braucht eine schnellere Verbindung. 1080p ist ein Full-HD-Bildschirm.',
  'settings.screen.source': 'So groß wie der Bildschirm',
  'settings.screen.fps': 'Bildrate',
  'settings.screen.fpsTip':
    'Bilder pro Sekunde. 60 ist flüssig für Spiele; 15 reicht für Text und braucht am wenigsten.',
  'settings.screen.bitrate': 'Bitrate',
  'settings.screen.bitrateTip':
    'Wie viele Daten deine Übertragung pro Sekunde senden darf. Mehr sieht besser aus. Alle Zuschauer bekommen dasselbe Bild, daher hilft ein niedrigerer Wert Zuschauern mit langsamer Verbindung.',
  'settings.screen.auto': 'Automatisch',
  'settings.screen.upTo': 'Mit diesen Einstellungen: bis zu {mbit} Mbit/s.',
  'settings.screen.now': 'Wird gerade gesendet: {detail}',
  'settings.screen.title': 'Fenstertitel beim Teilen mitsenden',
  'settings.screen.titleHint':
    'Teilst du ein Fenster, beginnt die Übertragung mit dessen Titel. Alle, die den Kanal sehen, und der Server können ihn lesen. Er steht unter deiner Vorschau; dort kannst du ihn ändern oder entfernen. Ausgeschaltet beginnt eine Übertragung ohne Titel.',
  'settings.screen.gpu': 'Übertragungen über die Grafikkarte kodieren',
  'settings.screen.gpuHint':
    'Überlässt den Prozessor dem Spiel. Unter Linux ist das experimentell und funktioniert mit Grafik von AMD und Intel; bleibt eine Übertragung schwarz, schalte es wieder aus.',
  'settings.screen.gpuRestart': 'Gilt ab dem nächsten Start der App.',

  'settings.messages.notifications': 'Benachrichtigungen',
  'settings.messages.notify': 'Mich über neue Nachrichten benachrichtigen, solange dieses Fenster im Hintergrund ist',
  'settings.messages.denied': 'Der Browser hat Benachrichtigungen für diese Seite nicht erlaubt.',
  'settings.messages.preview': 'Den Inhalt der Nachricht in der Benachrichtigung zeigen',
  'settings.messages.reactions': 'Auch benachrichtigen, wenn jemand auf eine meiner Nachrichten reagiert',
  'settings.messages.countHint':
    'Welche Nachrichten zählen (alle, nur Erwähnungen, keine), wird pro Server und pro Kanal gewählt: im Menü des Servers unter Benachrichtigungen. Dieser Schalter gilt nur für dieses Gerät.',
  'settings.messages.push': 'Mich über {server} auch benachrichtigen, wenn kein Schatter offen ist',
  'settings.messages.pushHint':
    'Gilt nur für {host}, woher diese Seite kommt: Für einen anderen Server schalte es unter dessen eigener Adresse ein. Es läuft über den Push-Dienst des Herstellers deines Browsers (Google, Mozilla, Apple oder Microsoft). Der erfährt, dass, wann und von welchem Server diesem Browser etwas geschickt wurde, aber nicht was. Die Benachrichtigung sagt nur, dass es eine neue Nachricht gibt. Solange eines deiner Geräte verbunden ist, kommt keine.',
  'settings.messages.pushUnable':
    'Das kann dieser Browser hier nicht. Füge diese Seite auf einem iPhone oder iPad zuerst zum Home-Bildschirm hinzu und öffne sie von dort. Dort hat sie eigene Daten: Importiere deine Identität dort.',
  'settings.messages.pushProblem': 'Das ließ sich nicht einrichten: {reason}',
  'settings.messages.blink': 'Symbol in der Taskleiste blinken lassen',
  'settings.messages.blinkJoin': 'Wenn jemand meinen Sprachkanal betritt',
  'settings.messages.blinkDm': 'Wenn eine Direktnachricht ankommt',
  'settings.messages.blinkPoke': 'Wenn mich jemand anstupst',
  'settings.messages.blinkStream': 'Wenn jemand in meinem Sprachkanal beginnt, den Bildschirm zu teilen',
  'settings.messages.blinkLeave': 'Wenn jemand meinen Sprachkanal verlässt',
  'settings.messages.blinkHint':
    'Nur solange dieses Fenster im Hintergrund ist; es hört auf, sobald du zurückkehrst. Ob und wie das Symbol blinkt, hängt vom System ab.',
  'settings.messages.blinkHintBrowser':
    'Nur solange dieser Tab im Hintergrund ist; es hört auf, sobald du zurückkehrst. Im Browser blinkt statt des Symbols der Titel des Tabs.',
  'settings.messages.photos': 'Fotos',
  'settings.messages.location': 'Standortdaten aus Fotos entfernen, bevor sie gesendet werden',

  'settings.look.theme': 'Design',
  'settings.look.system': 'Wie das System',
  'settings.look.accent': 'Eine eigene <accent>Akzentfarbe</accent>',
  'settings.look.accentTip':
    'Die eine Farbe, die zeigt, was dir gehört oder neu ist: der Hauptknopf, Zähler für Ungelesenes, deine Reaktionen und wer gerade spricht.',
  'settings.look.colour': 'Farbe',
  'settings.look.strength': 'Stärke',
  'settings.look.picks': 'Schnellauswahl',
  'settings.look.pick.red': 'Rot',
  'settings.look.pick.orange': 'Orange',
  'settings.look.pick.yellow': 'Gelb',
  'settings.look.pick.green': 'Grün',
  'settings.look.pick.teal': 'Türkis',
  'settings.look.pick.blue': 'Blau',
  'settings.look.pick.violet': 'Violett',
  'settings.look.pick.pink': 'Pink',
  'settings.look.preview': 'Vorschau',
  'settings.look.accentHint':
    'Jede Farbe geht. Das Design bestimmt, wie hell sie ist; eine kräftige Farbe, die es in dieser Helligkeit nicht gibt, etwa ein tiefes Rot in einem dunklen Design, wird nur so weit verschoben, dass Schrift auf ihr und neben ihr lesbar bleibt.',
  'settings.look.faces': 'Personen ohne Bild bekommen ein kleines, sprechendes Gesicht statt ihrer Initialen',
  'settings.look.lessMotion': 'Weniger Bewegung zeigen: Feuer und Gesichter stehen still, nichts blendet ein oder aus',

  'settings.language.label': 'Sprache',
  'settings.language.system': 'Systemsprache',

  'settings.theme.mossDark': 'Moos',
  'settings.theme.mossLight': 'Moos, hell',
  'settings.theme.contrastDark': 'Hoher Kontrast',
  'settings.theme.slate': 'Schiefer',
  'settings.theme.paper': 'Papier',
  'settings.theme.plum': 'Pflaume',
  'settings.theme.tide': 'Gezeiten',
  'settings.theme.dawn': 'Morgenrot',
  'settings.theme.oxblood': 'Ochsenblut',

  'settings.about.version': 'Schatter <mono>{version}</mono>, Build <mono>{build}</mono>',
  'settings.about.versionDesktop':
    'Schatter <mono>{version}</mono>, Build <mono>{build}</mono>, Desktop-App <mono>{desktop}</mono>',
  'settings.about.source': 'Schatter ist freie Software unter der AGPL, Version 3 oder später: <source>Der Quelltext</source> steht dir offen, zum Lesen, Ändern und Weitergeben.',
  'settings.about.changes': 'Was sich geändert hat',
  'settings.about.changesHint': 'Jede Version der Desktop-App, die neueste zuerst. Der Web-Client bekommt dieselben Änderungen, sobald sein Server aktualisiert wird.',
  'settings.about.unreleased': 'Noch nicht veröffentlicht',
  'settings.about.current': 'Diese Version',
  'settings.about.update': 'App aktualisieren',
  'settings.about.updateSigned': 'Die App hat geprüft, dass diese Version mit dem Release-Schlüssel von Schatter signiert ist, und prüft das Paket vor dem Installieren noch einmal.',
  'settings.about.updateHint': 'Die neue Version kommt von {server}. Nimm sie nur von einem Server, dem du vertraust: Die App hält deine Identität für jeden Server.',
  'settings.about.getApp': 'Desktop-App holen',
  'settings.about.twoApps': 'Du hast die Wahl: Beide verbinden sich mit denselben Servern und lassen sich nebeneinander benutzen.',
  'settings.about.nativeApp': 'Rust-Client',
  'settings.about.nativeHint':
    'Ein eigenständiges Programm ohne Browser darin, das kann, was du hier siehst. Neu und noch nicht auf vielen Rechnern erprobt, vor allem unter Windows. Beim ersten Start übernimmt es Identität, Server und Einstellungen aus der App mit dem Web-Client, falls sie auf diesem Rechner ist; aus dem Browser nimmst du deine Identität über „Profil“ mit.',
  'settings.about.webApp': 'App mit Web-Client',
  'settings.about.appHint':
    'Genau das, was du hier siehst, mit eigenem Fenster. Dazu ein Symbol im Infobereich, das zeigt, ob du stumm bist, und Tasten zum Stummschalten, die auch bei einem Spiel im Vordergrund wirken.',
  'settings.about.download': 'Version {version} herunterladen',
  'settings.about.hashTip':
    'Ein Fingerabdruck der Datei. Berechne ihn für die heruntergeladene Datei (Linux: sha256sum, Windows: certutil -hashfile FILE SHA256). Ist er derselbe wie dieser hier, ist die Datei unverändert angekommen.',

  // Das Bild hinter dem Kopf der eigenen Karte.
  'settings.card.title': 'Kartenbild',
  'settings.card.choose': 'Kartenbild wählen',
  'settings.card.fromKey': 'Jetzt zu sehen: aus deinem Schlüssel gemacht',
  'settings.card.worn': 'Jetzt zu sehen: der Gegenstand, den du trägst',
  'settings.card.hint':
    'PNG, JPEG oder GIF. Ein breites Band hinter dem Kopf deiner Karte, die sich überall öffnet, wo jemand auf dich zeigt. Ein Bild, das nicht breit ist, wird auf seine Mitte zugeschnitten. Ohne Bild zeigt deine Karte das Stück, das du trägst, oder ein Bild aus deinem Identitätsschlüssel.',
  'settings.card.hintSet': 'Deine Karte zeigt dieses Bild auf jedem Server, der eines annimmt, anstelle eines Stücks, das du trägst.',
};

export default de;
