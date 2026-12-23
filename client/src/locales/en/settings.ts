// English, the source language. Keys start with `settings.`.
export default {
  'settings.title': 'Settings',

  'settings.tab.profile': 'Profile',
  'settings.tab.voice': 'Voice',
  'settings.tab.screen': 'Screen sharing',
  'settings.tab.messages': 'Messages',
  'settings.tab.look': 'Appearance',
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
  'settings.identity.imported': 'Identity imported. Reconnecting as {name}.',

  'settings.voice.noBrowser': 'This browser does not support voice.',
  'settings.voice.needsHttps': 'Voice needs a secure connection. Open this server over HTTPS to use the microphone.',
  'settings.voice.microphone': 'Microphone',
  'settings.voice.systemDefault': 'System default',
  'settings.voice.microphoneN': 'Microphone {n}',
  'settings.voice.othersHearMe': 'Others hear me',
  'settings.voice.vad': 'When I speak',
  'settings.voice.open': 'Always',
  'settings.voice.ptt': 'Push to talk',
  'settings.voice.pttHint': 'Others hear you only while you hold this key. It works while this window has the focus.',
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
    'A program of its own, with no browser inside. New, not tried on many computers yet, and still without cards and cases. It makes an identity of its own: to stay the same person, export yours under “Profile” and import it there. New versions you download yourself.',
  'settings.about.webApp': 'App with the web client',
  'settings.about.appHint':
    'Just what you see here, in a window of its own. Also a tray icon that shows whether you are muted, and keys for muting that work while a game is in front.',
  'settings.about.download': 'Download version {version}',
  'settings.about.hashTip':
    'A fingerprint of the file. Work it out for the file you downloaded (Linux: sha256sum, Windows: certutil -hashfile FILE SHA256). If it is the same as this one, the file arrived unchanged.',

  // The picture behind the top of one's card.
  'settings.card.title': 'Card picture',
  'settings.card.choose': 'Choose a card picture',
  'settings.card.hint':
    'PNG, JPEG or GIF. A wide band behind the top of your card, which opens wherever someone points at you. A picture that is not wide is cut to its middle. Without one, your card shows the item you wear, or a picture made from your identity key.',
  'settings.card.hintSet': 'Your card shows this picture on every server that takes one, in place of an item you wear.',
} as const;
