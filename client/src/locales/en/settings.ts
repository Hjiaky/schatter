// English, the source language. Keys start with `settings.`.
export default {
  'settings.title': 'Settings',

  'settings.tab.profile': 'Profile',
  'settings.tab.voice': 'Voice',
  'settings.tab.camera': 'Camera',
  'settings.tab.screen': 'Screen sharing',
  'settings.tab.messages': 'Messages',
  'settings.tab.look': 'Appearance',
  'settings.tab.keys': 'Keys',
  'settings.tab.about': 'About',

  'settings.pressKey': 'Press a key',
  'settings.keyName.space': 'Space',
  'settings.keyName.leftCtrl': 'Left Ctrl',
  'settings.keyName.rightCtrl': 'Right Ctrl',
  'settings.keyName.leftShift': 'Left Shift',
  'settings.keyName.rightShift': 'Right Shift',
  'settings.keyName.leftAlt': 'Left Alt',
  'settings.keyName.rightAlt': 'Right Alt',
  'settings.keyName.capsLock': 'Caps Lock',

  'settings.picture.choose': 'Choose a picture',
  'settings.picture.hint': 'PNG, JPEG or GIF. Name and picture are shown to the members of every server you are on.',
  'settings.picture.guest': 'As a guest you cannot upload a picture. A moderator can make you a member.',

  'settings.identity.title': 'Identity',
  'settings.identity.about':
    'There is no account and no password. You are a <key>key</key> kept on this device, the same on every server. To be the same person on another device, export it here and import it there. Whoever holds the file can be you, so keep it safe.',
  'settings.identity.keyTip':
    'A long secret number that this device made up. It proves to every server that you are you. It never leaves this device unless you export it.',
  'settings.identity.pubKey': 'Public key',
  'settings.identity.pubKeyTip':
    'The half of your key that others may see. Servers and members know you by it; your name can change, this cannot. Sharing it is safe.',
  'settings.identity.export': 'Export to a file',
  'settings.identity.import': 'Import from a file',
  'settings.identity.already': 'That identity is the one in use here already.',
  'settings.identity.unnamed': 'Unnamed',
  'settings.identity.replaceTitle': 'Replace your identity?',
  'settings.identity.replaceBody':
    '“{name}” (key {key}) takes the place of “{current}” here, and every server sees the new key. “{current}” stays in this browser, but only an exported file brings it back.',
  'settings.identity.replace': 'Replace',
  'settings.identity.exportFirst': 'Export first',
  'settings.identity.neverSent': 'An identity file is never sent: it holds your key.',
  'settings.identity.imported': 'Identity imported. Reconnecting as {name}.',
  'settings.identity.exportTitle': 'Export “{name}”',
  'settings.identity.exportBody':
    'Whoever has this file can be you on every server. With a password on it, the file alone is of no use to them.',
  'settings.identity.protect': 'Protect the file with a password (recommended)',
  'settings.identity.password': 'Password',
  'settings.identity.passwordAgain': 'Password again',
  'settings.identity.passwordDiffers': 'The two passwords are not the same.',
  'settings.identity.passwordLost':
    'If you forget this password, there is no way back: nobody can open the file without it or give it another one.',
  'settings.identity.unprotected': 'Without a password, whoever finds this file is you. Keep it where only you can get at it.',
  'settings.identity.save': 'Save file',
  'settings.identity.locking': 'Locking…',
  'settings.identity.unlockTitle': 'Password for the file',
  'settings.identity.unlockBody': 'The file with “{name}” is protected with a password: the one chosen when it was exported.',
  'settings.identity.unlockLost': 'Without this password nobody can open the file.',
  'settings.identity.unlock': 'Open',
  'settings.identity.unlocking': 'Opening…',

  // Where the desktop programs keep the key
  'settings.keyring.sealed': 'Your key is sealed with this system’s keyring. Without your login here, what lies on the disk is of no use to anyone.',
  'settings.keyring.next':
    'Your key is being sealed with this system’s keyring. Once the next start has opened it that way, it no longer lies on the disk as it is.',
  'settings.keyring.boot':
    'Your key is being sealed with this system’s keyring. It still lies on the disk as it is, until this computer has been restarted and the keyring opens it again.',
  'settings.keyring.unsure':
    'This system does not say whether it was restarted since your key was sealed. The keyring might still forget it, so your key lies on the disk as it is.',
  'settings.keyring.unwritten': 'There is no room to store the sealed key, so your key lies on the disk as it is.',
  'settings.keyring.none': 'This system has no keyring, so your key lies on the disk as it is.',
  'settings.keyring.locked': 'This system’s keyring is locked, so your key lies on the disk as it is.',
  'settings.keyring.asks':
    'This system keeps keys in KWallet, which may ask for a password. Schatter does not do that to you by itself, so your key lies on the disk as it is.',
  'settings.keyring.late': 'This system’s keyring does not answer, so your key lies on the disk as it is.',
  'settings.keyring.wrong': 'This system’s keyring did not give back what it was given, so your key lies on the disk as it is.',
  'settings.keyring.off':
    'Sealing is switched off, so your key lies on the disk as it is: whoever gets at this disk can be you. This system’s keyring is left alone.',
  'settings.keyring.unseal': 'Switch sealing off',
  'settings.keyring.unsealTitle': 'Switch sealing off?',
  'settings.keyring.unsealBody':
    'Your key then lies on the disk as it is, and whoever gets at this disk can be you. In return Schatter never waits for this system’s keyring or its password again. “Seal it now” in the settings switches it back on.',
  'settings.keyring.backup': 'Keep an exported file somewhere else: it is the only way back if this computer or its keyring is lost.',
  'settings.keyring.seal': 'Seal it now',

  'settings.voice.noBrowser': 'This browser does not support voice.',
  'settings.voice.needsHttps': 'Voice needs a secure connection. Open this server over HTTPS to use the microphone.',
  'settings.voice.microphone': 'Microphone',
  'settings.voice.systemDefault': 'System default',
  'settings.voice.microphoneN': 'Microphone {n}',
  'settings.voice.output': 'Speakers or headphones',
  'settings.voice.outputN': 'Speakers {n}',
  'settings.voice.othersHearMe': 'Others hear me',
  'settings.voice.vad': 'When I speak',
  'settings.voice.open': 'Always',
  'settings.voice.ptt': 'Push to talk',
  'settings.voice.pttHint': 
    'Others hear you only while you hold this key. It works while this window has the focus. In a text field, a key that writes only writes; one like F8 works there too.',
  'settings.voice.pttHintAlso':
    'Others hear you only while you hold this key. In Schatter’s own text fields, a key that writes only writes; one like F8 works there too.',
  'settings.voice.pttHintPortal': 'Others hear you only while you hold this key, whichever program is in front.',
  // The key the desktop took is another one, or it cannot be told whether it is; named under it (`elsewhereKey`)
  'settings.voice.pttHintPortalOther':
    'Others hear you only while you hold the key your desktop uses, named below, whichever program is in front. If that is another than this one, this one works in this window only.',
  'settings.voice.elsewhere': 'Also while another program is in front, a game for instance',
  'settings.voice.elsewhereLook':
    'Only in a call and only this one key: Schatter looks whether it is held down, and keeps nothing of it. The other program still gets the key.',
  'settings.voice.elsewherePortal':
    'In a call your desktop passes on this one key, and may ask you first. Other programs do not get the key meanwhile.',
  'settings.voice.elsewhereNone':
    'This desktop passes no key on to a program in the background (on Wayland it needs the GlobalShortcuts portal for that). The key works in this window only.',
  'settings.voice.elsewhereWrites':
    'This key writes: if you type it in another program during a call, the others hear you while it is down. A key like F8 avoids that.',
  'settings.voice.elsewhereWritesPortal':
    'This key writes: during a call you cannot type it in any program. A key like F8 avoids that.',
  'settings.voice.elsewhereKey': 'The key your desktop uses for it: {key}',
  'settings.voice.elsewhereAsked': 'Your desktop has been asked for the key and has not answered yet.',
  'settings.voice.elsewhereRefused': 'This key cannot be recognised in other programs. Pick another one.',
  'settings.voice.elsewhereRefusedPortal':
    'Your desktop did not give Schatter the key. To ask again, switch this off and on, or look in the shortcuts of your desktop’s settings.',
  'settings.voice.openHint': 'The microphone stays open: others hear everything, also while you are quiet.',
  'settings.voice.gate': 'Open the microphone above',
  'settings.voice.gateTip':
    'How loud a sound must be before others hear it, in decibels: -70 is very quiet, -10 is loud. Raise it if your keyboard or breathing gets through. Lower it if the start of your words is cut off.',
  'settings.voice.levelIdle': 'Start the test, or join a voice channel, to see your level here.',
  'settings.voice.levelVoice':
    'Speak: the bar should pass the slider and change colour. Typing may pass the slider too, but only a voice keeps the microphone open.',
  'settings.voice.levelNoise':
    'Speak: the bar should pass the slider. Stay quiet: it should stay left of it. This browser cannot tell a voice from noise, so anything louder opens the microphone.',
  'settings.voice.noGate':
    'This browser cannot tell when you speak, so the microphone stays open as with "Always": others hear everything, also while you are quiet.',
  'settings.voice.hold': '<term>Keep it open after speech</term> for <value>{seconds} s</value>',
  'settings.voice.holdTip':
    'Bridges the short pauses between words. Longer: the end of a sentence is never cut off, but others hear more of your room after you stop.',
  'settings.voice.test': 'Test microphone',
  'settings.voice.stopTest': 'Stop the test',
  'settings.voice.monitor': 'Hear what the others hear from me (use headphones)',
  'settings.voice.joinMuted': 'Join voice channels with the microphone muted',

  'settings.sound.title': 'Clean up my sound',
  'settings.sound.noise': 'Noise suppression',
  'settings.sound.noiseTip':
    'Takes steady background noise out of your microphone: a fan, a hum, rain. Switch it off if your voice sounds dull or music gets mangled.',
  'settings.sound.echo': 'Echo cancellation',
  'settings.sound.echoTip':
    'Keeps your microphone from sending what your speakers play, so the others do not hear themselves back. With headphones it is not needed.',
  'settings.sound.gain': 'Automatic microphone level',
  'settings.sound.gainTip':
    'Turns your microphone up while you are quiet and down while you are loud, so the others hear you at an even level.',

  'settings.tones.title': 'Tones',
  'settings.tones.toggle': 'Tone when someone joins, leaves or shares their screen, and when you switch your microphone or the sound off or on',
  'settings.tones.volume': 'Volume of these tones',
  'settings.tones.hint': 'How loud one person is: the slider under their name in the voice channel. The soundboard has its own.',

  'settings.keys.title': 'Keys that work in other programs',
  'settings.keys.mute': 'Mute',
  'settings.keys.deafen': 'Deafen',
  'settings.keys.deafenTip': 'You hear nobody, and nobody hears you.',
  'settings.keys.none': 'None',
  'settings.keys.taken': 'This key is taken',
  'settings.keys.unusable': 'This key cannot be used',
  'settings.keys.rules':
    'They work while a game or another window is in front. A key needs Ctrl, Alt or <modkey>Super</modkey>, unless it is F1 to F24. Only letters, digits and F-keys.',
  'settings.keys.superTip': 'The key with the Windows sign; Command on a Mac.',

  'settings.shortcuts.voice': 'Join the first voice channel of this server, or leave voice',
  'settings.shortcuts.nextVoice': 'Go to the next voice channel',
  'settings.shortcuts.mute': 'Mute, or unmute',
  'settings.shortcuts.deafen': 'Deafen, or undeafen',
  'settings.shortcuts.gate': 'Send the microphone always, or only when you speak',
  'settings.shortcuts.eph': 'Write an ephemeral message, or stop',
  'settings.shortcuts.share': 'Share your screen, or stop',
  'settings.shortcuts.watch': 'Watch the next screen shared; once you watch them all, stop',
  'settings.shortcuts.nextChannel': 'Next text channel',
  'settings.shortcuts.nextServer': 'Next server',
  'settings.shortcuts.settings': 'Settings',
  'settings.shortcuts.game': 'Play the game picked under Games at this window, or close the game',
  'settings.shortcuts.invite': 'Invite this channel to the game picked, or close the game',
  'settings.shortcuts.joinGame': 'Join the newest game invitation here',
  'settings.shortcuts.gameSound': 'Game sounds on or off',
  'settings.shortcuts.hint': 'They work while you write, too.',
  'settings.shortcuts.browser':
    'In a browser the keys are Alt+Shift and a letter, so that the browser keeps its own Ctrl keys; the next channel has no key there. The desktop app has them all with Ctrl.',
  'settings.shortcuts.ctrl': 'Ctrl',
  'settings.shortcuts.shift': 'Shift',
  'settings.shortcuts.pageDown': 'Page Down',

  // Settings → Camera.
  'settings.camera.device': 'Camera',
  'settings.camera.deviceN': 'Camera {n}',
  'settings.camera.res': 'Resolution',
  'settings.camera.resTip': 'How many dots the picture has. 720p is plenty for a face; more needs a faster connection.',
  'settings.camera.fps': 'Frame rate',
  'settings.camera.fpsTip': 'Pictures per second. 30 is smooth; 15 needs less.',
  'settings.camera.upTo': 'With these choices: up to {mbit} Mbit/s for everyone who watches you live.',
  'settings.camera.look': 'Show the picture',
  'settings.camera.lookAway': 'Hide the picture',
  'settings.camera.ask': 'Show me the picture before my camera goes on',
  'settings.camera.askHint': 'Off, the camera button sends your picture at once.',

  'settings.screen.what': 'What you share',
  'settings.screen.detail': 'Text and code',
  'settings.screen.motion': 'Games and video',
  'settings.screen.hint':
    'When the connection is tight, text and code stays sharp and may stutter; games and video stay smooth and get coarser. Each kind keeps its own frame rate.',
  'settings.screen.res': 'Resolution',
  'settings.screen.resTip':
    'How many dots the picture has. More shows small writing clearly and needs a faster connection. 1080p is a full HD screen.',
  'settings.screen.source': 'As large as the screen',
  'settings.screen.fps': 'Frame rate',
  'settings.screen.fpsTip': 'Pictures per second. 60 is smooth for games; 15 is enough for text and needs the least.',
  'settings.screen.bitrate': 'Bitrate',
  'settings.screen.bitrateTip':
    'How much data your share may send each second. More looks better. Everyone watching gets the same picture, so a lower value helps a viewer on a slow connection.',
  'settings.screen.auto': 'Automatic',
  'settings.screen.upTo': 'With these choices: up to {mbit} Mbit/s.',
  'settings.screen.now': 'Sending now: {detail}',
  'settings.screen.title': 'Send the window title when sharing',
  'settings.screen.titleHint':
    'A share of a window starts with the title of that window, for everyone who sees the channel and for the server to read. It stands under your preview, where you can change it or take it away. Switched off, a share starts without a title.',
  'settings.screen.gpu': 'Encode shares on the graphics card',
  'settings.screen.gpuHint':
    'Leaves the processor to the game. On Linux this is experimental and works with AMD and Intel graphics; if a share stays black, switch it off again.',
  'settings.screen.gpuRestart': 'Applies the next time the app starts.',

  'settings.messages.notifications': 'Notifications',
  'settings.messages.notify': 'Notify me about new messages while this window is in the background',
  'settings.messages.denied': 'The browser did not allow notifications for this page.',
  'settings.messages.preview': 'Show what the message says in the notification',
  'settings.messages.reactions': 'Also notify me when someone reacts to a message of mine',
  'settings.messages.countHint':
    'Which messages count (every one, only mentions, none) is chosen per server and per channel: the server\'s menu, Notifications. This switch is for this device only.',
  'settings.messages.push': 'Also notify me about {server} while no Schatter is open',
  'settings.messages.pushHint':
    'Covers only {host}, where this page comes from: for another server, switch it on at that server\'s own address. It goes through the push service of your browser\'s maker (Google, Mozilla, Apple or Microsoft), which learns that this browser was sent something, when and by which server, but not what. The notification says only that there is a new message. None comes while any of your devices is connected.',
  'settings.messages.pushUnable':
    'This browser cannot do that here. On an iPhone or iPad, first add this page to the Home Screen and open it from there. It keeps its own data: import your identity there.',
  'settings.messages.pushProblem': 'This could not be set up: {reason}',
  'settings.messages.blink': 'Blink the taskbar icon',
  'settings.messages.blinkJoin': 'When someone joins my voice channel',
  'settings.messages.blinkDm': 'When a direct message arrives',
  'settings.messages.blinkPoke': 'When someone pokes me',
  'settings.messages.blinkStream': 'When someone in my voice channel starts sharing their screen',
  'settings.messages.blinkLeave': 'When someone leaves my voice channel',
  'settings.messages.blinkHint':
    'Only while this window is in the background; it stops when you return to it. Whether and how the icon blinks depends on the system.',
  'settings.messages.blinkHintBrowser':
    'Only while this tab is in the background; it stops when you return to it. In a browser the tab\'s title blinks instead of the icon.',
  'settings.messages.photos': 'Photos',
  'settings.messages.location': 'Remove location data from photos before they are sent',

  'settings.look.theme': 'Theme',
  'settings.look.system': 'Same as the system',
  'settings.look.accent': 'An <accent>accent colour</accent> of my own',
  'settings.look.accentTip':
    'The one colour that marks what is yours or new: the main button, unread counts, your reactions, who is speaking.',
  'settings.look.colour': 'Colour',
  'settings.look.strength': 'Strength',
  'settings.look.picks': 'Quick picks',
  'settings.look.pick.red': 'Red',
  'settings.look.pick.orange': 'Orange',
  'settings.look.pick.yellow': 'Yellow',
  'settings.look.pick.green': 'Green',
  'settings.look.pick.teal': 'Teal',
  'settings.look.pick.blue': 'Blue',
  'settings.look.pick.violet': 'Violet',
  'settings.look.pick.pink': 'Pink',
  'settings.look.preview': 'Preview',
  'settings.look.accentHint':
    'Any colour works. The theme decides how light it is; a strong colour that does not exist at that lightness, like a deep red on a dark theme, is moved only as far as writing on it and next to it stays readable.',
  'settings.look.faces': 'People without a picture get a small face that talks, instead of their initials',
  'settings.look.lessMotion': 'Show less motion: the fire and the faces stand still, and nothing fades',

  'settings.language.label': 'Language',
  'settings.language.system': 'System language',

  'settings.theme.mossDark': 'Moss',
  'settings.theme.mossLight': 'Moss, light',
  'settings.theme.contrastDark': 'High contrast',
  'settings.theme.slate': 'Slate',
  'settings.theme.paper': 'Paper',
  'settings.theme.plum': 'Plum',
  'settings.theme.tide': 'Tide',
  'settings.theme.dawn': 'Dawn',
  'settings.theme.oxblood': 'Oxblood',

  'settings.about.version': 'Schatter <mono>{version}</mono>, build <mono>{build}</mono>',
  'settings.about.versionDesktop': 'Schatter <mono>{version}</mono>, build <mono>{build}</mono>, desktop app <mono>{desktop}</mono>',
  'settings.about.source': 'Schatter is free software under the AGPL, version 3 or later: <source>its source</source> is yours to read, change and pass on.',
  'settings.about.changes': 'What changed',
  'settings.about.changesHint': 'Each version of the desktop app, newest first. The web client gets the same changes when its server is updated.',
  'settings.about.unreleased': 'Not released yet',
  'settings.about.current': 'This version',
  'settings.about.update': 'Update the app',
  'settings.about.updateSigned': 'The app has checked that this version is signed with the Schatter release key, and checks the package again before it installs it.',
  'settings.about.updateHint': 'The new version comes from {server}. Only take it from a server you trust: the app holds your identity for every server.',
  'settings.about.getApp': 'Get the desktop app',
  'settings.about.twoApps': 'The choice is yours: both connect to the same servers, and you can use them side by side.',
  'settings.about.nativeApp': 'Rust client',
  'settings.about.nativeHint':
    'A program of its own, with no browser inside, that does what you see here. New, and not tried on many computers yet, least of all on Windows. On its first start it takes over identity, servers and settings from the app with the web client, if that is on this computer; from the browser you take your identity along under “Profile”.',
  'settings.about.webApp': 'App with the web client',
  'settings.about.appHint':
    'Just what you see here, in a window of its own. Also a tray icon that shows whether you are muted, and keys for muting that work while a game is in front.',
  'settings.about.download': 'Download version {version}',
  'settings.about.hashTip':
    'A fingerprint of the file. Work it out for the file you downloaded (Linux: sha256sum, Windows: certutil -hashfile FILE SHA256). If it is the same as this one, the file arrived unchanged.',

  // The picture behind the top of one's card.
  'settings.card.title': 'Card picture',
  'settings.card.choose': 'Choose a card picture',
  'settings.card.fromKey': 'Shown now: made from your key',
  'settings.card.worn': 'Shown now: the item you wear',
  'settings.card.hint':
    'PNG, JPEG or GIF. A wide band behind the top of your card, which opens wherever someone points at you. A picture that is not wide is cut to its middle. Without one, your card shows the item you wear, or a picture made from your identity key.',
  'settings.card.hintSet': 'Your card shows this picture on every server that takes one, in place of an item you wear.',
} as const;
