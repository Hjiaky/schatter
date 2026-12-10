import type en from '../en/sidebar';

const de: Record<keyof typeof en, string> = {
  // The server menu, above the channel list.
  'sidebar.menu.invite': 'Leute einladen',
  'sidebar.menu.files': 'Dateien',
  'sidebar.menu.groups': 'Gruppen und Zugriff',
  'sidebar.menu.notifications': 'Benachrichtigungen',
  'sidebar.menu.moderation': 'Moderation',
  'sidebar.menu.serverSettings': 'Servereinstellungen',
  'sidebar.menu.copyAddress': 'Adresse kopieren',
  'sidebar.menu.leaveServer': 'Server verlassen',
  'sidebar.menu.removeFromList': 'Aus Liste entfernen',

  // Confirmations.
  'sidebar.confirm.deleteTitle': '{name} löschen?',
  'sidebar.confirm.deleteTextBody': 'Der Kanal und alle seine Nachrichten werden für alle entfernt.',
  'sidebar.confirm.deleteVoiceBody': 'Alle im Kanal werden getrennt.',
  'sidebar.confirm.deleteVoiceTextBody': 'Alle im Kanal werden getrennt, und alle seine Nachrichten werden für alle entfernt.',
  'sidebar.confirm.leaveTitle': '{name} verlassen?',
  'sidebar.confirm.leaveBody': 'Du bist dann kein Mitglied mehr und brauchst eine Einladung, um zurückzukommen. Deine Nachrichten bleiben mit deinem Namen erhalten.',
  'sidebar.confirm.leave': 'Verlassen',
  'sidebar.confirm.removeTitle': '{name} entfernen?',
  'sidebar.confirm.removeBody': 'Er verschwindet aus deiner Liste. Deine Mitgliedschaft auf dem Server bleibt bestehen, und du kannst ihn jederzeit wieder hinzufügen.',

  // Sections and channels.
  'sidebar.section.directMessages': 'Direktnachrichten',
  'sidebar.section.archived': 'Archiviert',
  'sidebar.dm.none': 'Noch keine Direktnachrichten. Beginne eine mit dem Plus oben.',
  'sidebar.dm.new': 'Neue Direktnachricht',
  'sidebar.dm.search': 'Mitglied suchen',
  'sidebar.dm.nobody': 'Niemand gefunden.',
  'sidebar.channel.joinHint': 'Klick öffnet den Chat, Doppelklick tritt bei',
  'sidebar.dm.pick': 'Wähle links eine Unterhaltung.',
  'sidebar.section.archivedDms': 'Archivierte Direktnachrichten',
  'sidebar.dm.archive': 'Unterhaltung mit {name} archivieren',
  'sidebar.dm.archiveShort': 'Archivieren (eine neue Nachricht holt sie zurück)',
  'sidebar.dm.unarchive': 'Unterhaltung mit {name} aus dem Archiv holen',
  'sidebar.dm.unarchiveShort': 'Aus dem Archiv holen',
  'sidebar.section.text': 'Textkanäle',
  'sidebar.section.textChannels': 'Textkanäle',
  'sidebar.section.voice': 'Sprachkanäle',
  'sidebar.section.voiceChannels': 'Sprachkanäle',
  'sidebar.channel.newText': 'Neuer Textkanal',
  'sidebar.channel.newVoice': 'Neuer Sprachkanal',
  'sidebar.channel.chat': 'Nachrichten von {name}',
  'sidebar.channel.files': 'Dateien von {name}',
  'sidebar.channel.settings': 'Einstellungen von {name}',
  'sidebar.channel.delete': '{name} löschen',
  'sidebar.unread': 'Ungelesen',
  'sidebar.mentions_one': '{count} Erwähnung',
  'sidebar.mentions_other': '{count} Erwähnungen',

  // The server picture above the channels.
  'sidebar.banner.show': 'Serverbild anzeigen',
  'sidebar.banner.hide': 'Serverbild ausblenden',

  // People in a voice channel.
  'sidebar.occupant.mutedByModerator': 'Von einem Moderator stummgeschaltet',
  'sidebar.occupant.listenOnly': 'Darf hier nicht sprechen',
  'sidebar.occupant.deafened': 'Ton ausgeschaltet',
  'sidebar.occupant.muted': 'Stumm',
  'sidebar.occupant.sharing': 'Teilt einen Bildschirm',
  'sidebar.screen.stopWatching': 'Bildschirm von {name} nicht mehr ansehen',
  'sidebar.screen.watch': 'Bildschirm von {name} ansehen',
  'sidebar.screen.stopWatchingShort': 'Nicht mehr ansehen',
  'sidebar.screen.watchShort': 'Bildschirm ansehen',
  'sidebar.volume.label': 'Lautstärke von {name}: {percent} %',

  // The voice panel.
  'sidebar.voice.sharing': 'Bildschirm wird geteilt',
  'sidebar.voice.connected': 'Sprachchat verbunden',
  'sidebar.voice.listenOnly': 'Du darfst hier nicht sprechen',
  'sidebar.voice.connecting': 'Verbindung wird hergestellt',
  'sidebar.voice.reconnecting': 'Verbindung wird wiederhergestellt',
  'sidebar.voice.unavailable': 'Sprachchat nicht verfügbar',
  'sidebar.voice.mute': 'Stummschalten',
  'sidebar.voice.unmute': 'Stummschaltung aufheben',
  'sidebar.voice.deafen': 'Ton ausschalten',
  'sidebar.voice.undeafen': 'Ton einschalten',
  'sidebar.voice.soundboard': 'Soundboard',
  'sidebar.voice.share': 'Bildschirm teilen',
  'sidebar.voice.noShare': 'Du darfst hier keinen Bildschirm teilen',
  'sidebar.voice.stopShare': 'Bildschirmübertragung beenden',
  'sidebar.voice.stopShareShort': 'Teilen beenden',
  'sidebar.voice.stateOn': 'Mikrofon an',
  'sidebar.voice.stateMuted': 'Stumm',
  'sidebar.voice.stateDeafened': 'Ton aus',
  'sidebar.voice.leave': 'Sprachkanal verlassen',
  'sidebar.dismiss': 'Ausblenden',
  'sidebar.share.menu': 'Was du teilst',
  'sidebar.share.question': 'Was teilst du?',
  'sidebar.share.detail': 'Text und Code, bleibt scharf',
  'sidebar.share.motion': 'Ein Spiel oder Video, bleibt flüssig',

  // The user panel at the bottom.
  'sidebar.user.settings': 'Einstellungen',

  // The server rail.
  'sidebar.rail.servers': 'Server',
  'sidebar.rail.unread': 'Ungelesene Nachrichten',
  'sidebar.addServer': 'Server hinzufügen',

  // Connection states, shown instead of a chat.
  'sidebar.nav.open': 'Navigation öffnen',
  'sidebar.conn.addToBegin': 'Füge einen Server hinzu, um loszulegen.',
  'sidebar.conn.inviteOnly': 'Dieser Server ist nur mit Einladung zugänglich.',
  'sidebar.conn.inviteField': 'Einladungslink oder Code',
  'sidebar.conn.join': 'Beitreten',
  'sidebar.conn.trustIdentity': 'Der neuen Identität vertrauen',
  'sidebar.conn.tryAgain': 'Erneut versuchen',
  'sidebar.conn.offline': '{name} ist nicht erreichbar. Neuer Versuch läuft (Versuch {tries} von {limit}).',
  'sidebar.conn.tryNow': 'Jetzt versuchen',
  'sidebar.conn.noChannels': 'Hier gibt es noch keine Textkanäle.',
  'sidebar.conn.connecting': 'Verbindung zu {name} wird hergestellt',

  // The first-run screen.
  'sidebar.welcome.name': 'Wie sollen die Leute dich nennen?',
  'sidebar.welcome.continue': 'Weiter',
  'sidebar.welcome.file': 'Ich habe eine Identitätsdatei…',
  'sidebar.welcome.taken': 'Deine Identität aus der Datei, Schlüssel {key}.',
  'sidebar.welcome.hint': 'Kein Konto, keine E-Mail. Deine Identität ist ein Schlüssel, der auf diesem Gerät bleibt.',

  // The app's own notices, at the top of the window.
  'sidebar.app.desktopNotice': 'Version {version} der App ist auf {server} verfügbar. <link>Herunterladen</link>',
  'sidebar.app.updateOffer': 'Version {version} der App ist auf {server} verfügbar.',
  'sidebar.app.update': 'Aktualisieren',
  'sidebar.app.updateLoading': 'Version {version} wird von {server} geladen: {part} %',
  'sidebar.app.updateLoaded': 'Version {version} ist geladen. Die App jetzt neu starten, um sie zu installieren? Ein laufendes Gespräch endet.',
  'sidebar.app.restart': 'Jetzt neu starten',
  'sidebar.app.updateFailed': 'Version {version} von {server} konnte nicht installiert werden. <link>Selbst herunterladen</link>',
  'sidebar.app.updated': 'Schatter ist jetzt Version {version}.',
  'sidebar.app.whatChanged': 'Was sich geändert hat',
  'sidebar.app.updateReady': 'Auf diesem Server liegt eine neue Version von Schatter bereit.',
  'sidebar.app.reload': 'Neu laden',
  'sidebar.app.later': 'Später',
  'sidebar.app.closePanel': 'Leiste schließen',

  'sidebar.user.collection': 'Deine Sammlung',
  'sidebar.user.collectionWaiting_one': 'Deine Sammlung: {count} Kiste zu öffnen',
  'sidebar.user.collectionWaiting_other': 'Deine Sammlung: {count} Kisten zu öffnen',
};

export default de;
