// Encrypted channels (docs/design/channel-encryption.md).
export default {
  // Making one.
  'encrypted.make': 'Encrypted',
  'encrypted.makeWhy':
    'What is written here is sealed on your devices. The person running this server sees the channel’s name and topic, who is in it and who writes when, but not what. This can never be turned off for this channel.',
  'encrypted.makePrice':
    'New people see nothing from before they came, the server cannot search here, and if everybody loses their devices, what was written is gone for good.',
  'encrypted.makeNotYet':
    'Not here yet: files, games and calls. In a browser, what you can read goes once its storage is cleared; the apps keep it.',
  'encrypted.makeThen': 'At first only you are in it. You let the others in afterwards.',
  'encrypted.trial': 'trial',
  'encrypted.trialWhy': 'Nobody from outside has looked over this encryption yet. Do not rely on it where a lot depends on it.',
  'encrypted.lock': 'Encrypted channel',
  'encrypted.letPeopleIn': 'Let people in',

  // Where it cannot be, and why.
  'encrypted.cannot':
    'Encrypted channels do not open here: this browser lacks something they need, or the server is not reached over HTTPS. Everything else works as usual.',
  'encrypted.cannotStore':
    'Encrypted channels do not open here: this browser let nothing be stored. Free some space, or allow this site to keep data.',
  'encrypted.cannotEnded': 'Encrypted channels stopped working in this window. Load it again.',
  'encrypted.off': 'This server does not serve encrypted channels at the moment. Nothing can be read or written here.',

  // At its beginning, and when it cannot be read.
  'encrypted.begin': 'You can read from here on.',
  'encrypted.beginBrowser':
    'In a browser this page comes from the server, and its storage can be cleared: then you no longer see here what was written before. The apps protect better and keep what you can read.',
  'encrypted.waiting': 'Catching up with this channel…',
  'encrypted.waitingKeeper': 'Waiting for a keeper of this channel to let you in again.',
  'encrypted.closed': 'You are not in this channel.',
  'encrypted.closedAdmin':
    'You are not in this channel and cannot read it. You can see its name and who is on its list, take people out and delete it. Only one of its keepers can let you in.',
  'encrypted.missed': 'This device could not follow for a while. What was written in between stays closed here.',
  'encrypted.missing': 'The encrypted channel “{name}” is no longer listed by this server, and nobody is seen to have deleted it.',
  'encrypted.left': 'The encrypted channel “{name}” is no longer open to you.',
  'encrypted.missingForget': 'Forget it',
  'encrypted.missingForgetWhy': 'What you could read in “{name}” is gone from this device then, for good, also if the server lists it again.',

  // A message that does not open.
  'encrypted.shut.noKey': 'Written while this device was not in the channel.',
  'encrypted.shut.split': 'Not shown: the server keeps two versions of this channel, and this belongs to the other one. Compare the channel’s code with the others.',
  'encrypted.shut.author': 'Not shown: whoever it is said to be from was not in the channel then.',
  'encrypted.shut.old': 'Not shown: somebody put this here later than it says.',
  'encrypted.shut.form': 'Not shown: it was not encrypted.',
  'encrypted.shut.damaged': 'This message cannot be opened.',
  'encrypted.sendWait': 'Goes out as soon as this channel has changed its keys…',
  'encrypted.noFiles': 'Files cannot be sent in encrypted channels yet.',
  'encrypted.noEdit': 'This device cannot edit this message: it was written before it was here.',
  'encrypted.notNow': 'Not sent: nothing can be written in this channel at the moment.',
  'encrypted.noKeyCame': 'Not sent: this channel did not get done changing its keys.',
  'encrypted.stopped': 'Not sent: it would have gone out unencrypted.',
  'encrypted.eph': 'Ephemeral: only people online now get it, and nothing is stored. It is encrypted.',
  'encrypted.before_one': '{count} message from before this device was in the channel. It stays closed here.',
  'encrypted.before_other': '{count} messages from before this device was in the channel. They stay closed here.',

  // Who can read this.
  'encrypted.readers': 'Who can read this',
  'encrypted.readersWhy': 'These people can read along, each with the devices named here. The list comes from the channel itself; names and pictures come from the server.',
  'encrypted.devices_one': '{count} device',
  'encrypted.devices_other': '{count} devices',
  'encrypted.kind.web': 'Browser',
  'encrypted.kind.desktop': 'Desktop app',
  'encrypted.kind.native': 'Native app',
  'encrypted.kind.android': 'Android',
  'encrypted.kind.bot': 'Bot',
  'encrypted.browserWhy': 'The server could give a browser a page that passes on what it shows. That a device is no browser is only its own word.',
  'encrypted.botWhy': 'Whoever runs this bot reads along.',
  'encrypted.code': 'Code of the channel',
  'encrypted.codeWhy': 'Whoever sees the same code is in the same channel. Compare it over another way, reading it out on the phone for example, and at the same time: it changes whenever somebody comes or goes.',

  // Keepers.
  'encrypted.keeper': 'Keeper',
  'encrypted.keeperWhy': 'Keepers let people in, and only they can repair the channel.',
  'encrypted.keeperMake': 'Make a keeper',
  'encrypted.keeperTake': 'No longer a keeper',
  'encrypted.keeperAlone': 'You are the only keeper. Name a second one: without a keeper nobody can be let in, and a broken channel cannot be repaired.',
  'encrypted.keeperNone': 'This channel has no keeper any more. Nobody new can be let in.',
  'encrypted.letIn': 'Let in',
  'encrypted.letInWho': 'Let somebody in',
  'encrypted.listed': 'Waiting to be let in',
  'encrypted.listedWhy': 'They are on the server’s list and have no device in the channel: all of theirs are new, or were away for long. Let in only whom you expect here.',
  'encrypted.listedAdmin': 'On its list, as the server has it',
  'encrypted.busy': 'Not possible right now: another change to this channel is under way. Try again in a moment.',
  'encrypted.letInWhy': '{name} can read from now on, on all their devices.',
  'encrypted.takeOut': 'Take out',
  'encrypted.takeOutWhy': '{name} keeps what they could read so far, and gets nothing new.',
  'encrypted.leave': 'Leave',
  'encrypted.leaveWhy': 'You can then read nothing here any more, not even what was written so far. Only a keeper can let you in again, and what you could read does not come back.',
  'encrypted.noDevice': '{name} has no device that can read encrypted channels, and cannot be let in yet.',
  'encrypted.full': 'An encrypted channel has room for {people} people with {devices} devices.',

  // Lines in the channel.
  'encrypted.line.letIn': '{name} let {who} in',
  'encrypted.line.takenOut': '{who} is no longer in this channel',
  'encrypted.line.device': '{name} uses a new device ({kind})',
  'encrypted.line.deviceGone': 'A device of {name} was removed ({kind})',
  'encrypted.line.keeper': '{name} made {who} a keeper',
  'encrypted.line.keeperGone': '{who} is no longer a keeper',
  'encrypted.line.restarted': '{name} began this channel’s encryption anew',

  // What went wrong.
  'encrypted.strangers': 'The server no longer has what happened here while this device was away. New since then: {names}. Look whether that is right before you write.',
  'encrypted.strangersFine': 'That is right',
  'encrypted.broken.setBack': 'The server was set back to an earlier state. Nothing can be written here until a keeper repairs the channel.',
  'encrypted.broken.rules': 'The server passed on a change that nobody may make. Nothing is written here until a keeper repairs the channel.',
  'encrypted.broken.split': 'What the server shows of this channel does not fit what happened in it. Nothing is written here until a keeper repairs it.',
  'encrypted.broken.full': 'This channel has changed its keys too often for this device. What you have can still be read; make a new channel.',
  'encrypted.bad': 'A device of {name} lost the thread at a change {who} made, and comes back in by itself.',
  'encrypted.badNobody': 'A device of {name} lost the thread at a change to this channel, and comes back in by itself.',
  'encrypted.repair': 'Repair this channel',
  'encrypted.repairWhy':
    'It gets new keys, and the people below are let in again. Look at who was removed of late: after a backup was put back, the server may have them on its list again. What could be read so far stays readable.',
  'encrypted.repairWithout': 'Leave {name} out',

  // One's own devices.
  'encrypted.own': 'Your devices',
  'encrypted.ownWhy': 'Each app and each browser you use here is a device of its own. At most {count}.',
  'encrypted.ownThis': 'This device',
  'encrypted.ownSeen': 'Last connected {date}',
  'encrypted.ownSince': 'Since {date}',
  'encrypted.ownNew': 'A new device uses your identity: {kind}',
  'encrypted.ownNewWhy': 'If that was not you, somebody has your identity file. Make a new identity, and have a keeper take the old one out.',
  'encrypted.ownRemove': 'Remove device',
  'encrypted.ownRemoveWhy':
    'For a device you no longer use. It does not help against a thief: every device holds your identity and can come back with it. Then you need a new identity.',
  'encrypted.ownGone': 'You removed this device from another one of yours. What it could read stays, and it gets nothing new.',
  'encrypted.ownAgain': 'Use this device again',
  'encrypted.ownFull': 'You have {count} devices here, the most there can be. Remove one you no longer use.',
};
