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
  'encrypted.makeThen': 'At first only you are in it. You add the others afterwards.',
  'encrypted.trial': 'trial',
  'encrypted.trialWhy': 'Nobody from outside has looked over this encryption yet. Do not rely on it where a lot depends on it.',
  'encrypted.lock': 'Encrypted channel',
  'encrypted.letPeopleIn': 'Add people',

  // Where it cannot be, and why.
  'encrypted.cannot':
    'Encrypted channels do not work here: this browser lacks something they need, or the server is not reached over HTTPS. Everything else works as usual.',
  'encrypted.cannotStore':
    'Encrypted channels do not work here: this browser could not store anything. Free some space, or allow this site to store data.',
  'encrypted.cannotEnded': 'Encrypted channels stopped working in this window. Load it again.',
  'encrypted.off': 'Encrypted channels are not available on this server at the moment. Nothing can be read or written here.',

  // At its beginning, and when it cannot be read.
  'encrypted.begin': 'You can read from here on.',
  'encrypted.beginBrowser':
    'In a browser this page comes from the server, and its storage can be cleared: then you no longer see here what was written before. The apps protect better and keep what you can read.',
  'encrypted.waiting': 'Updating this channel…',
  'encrypted.waitingKeeper': 'You have to wait until a manager of this channel adds you again.',
  'encrypted.closed': 'You are not in this channel.',
  'encrypted.closedAdmin':
    'You are not in this channel and cannot read it. As an admin you can see its name and its list, remove people and delete it. Only a manager of this channel can add you.',
  'encrypted.missed': 'This device was not up to date for a while. What was written in that time cannot be read here.',
  'encrypted.missing': 'The encrypted channel “{name}” is no longer on this server, and there is no sign that anybody deleted it.',
  'encrypted.left': 'You no longer have access to the encrypted channel “{name}”.',
  'encrypted.missingForget': 'Forget it',
  'encrypted.missingForgetWhy': 'What you could read in “{name}” is then gone from this device for good, even if the channel turns up on the server again.',

  // A message that does not open.
  'encrypted.shut.noKey': 'Written while this device was not in the channel.',
  'encrypted.shut.split': 'Not shown: there are two versions of this channel on the server, and this belongs to the other one. Compare the channel’s code with the others.',
  'encrypted.shut.author': 'Not shown: the person this is said to be from was not in the channel then.',
  'encrypted.shut.old': 'Not shown: this was put here later than it says.',
  'encrypted.shut.form': 'Not shown: it was not encrypted.',
  'encrypted.shut.damaged': 'This message cannot be opened.',
  'encrypted.sendWait': 'Will be sent as soon as this channel has new keys…',
  'encrypted.noFiles': 'You cannot send files in encrypted channels yet.',
  'encrypted.noEdit': 'You cannot edit this message on this device: it is older than the device in this channel.',
  'encrypted.notNow': 'Not sent: nothing can be written in this channel at the moment.',
  'encrypted.noKeyCame': 'Not sent: this channel did not get its new keys in time.',
  'encrypted.stopped': 'Not sent: it would have been sent unencrypted.',
  'encrypted.eph': 'Ephemeral: only people online now get it, and nothing is stored. It is encrypted.',
  'encrypted.before_one': '{count} message from before this device was in the channel. It cannot be read here.',
  'encrypted.before_other': '{count} messages from before this device was in the channel. They cannot be read here.',

  // Who can read this.
  'encrypted.readers': 'Who can read this',
  'encrypted.readersWhy': 'These people can read along, with the devices named here. The list comes from the channel itself; names and pictures come from the server.',
  'encrypted.devices_one': '{count} device',
  'encrypted.devices_other': '{count} devices',
  'encrypted.kind.web': 'Browser',
  'encrypted.kind.desktop': 'Desktop app',
  'encrypted.kind.native': 'Native app',
  'encrypted.kind.android': 'Android',
  'encrypted.kind.bot': 'Bot',
  'encrypted.browserWhy': 'The server could send a browser a page that passes on the content. A device says itself whether it is a browser; that cannot be checked.',
  'encrypted.botWhy': 'Whoever runs this bot reads along.',
  'encrypted.code': 'Code of the channel',
  'encrypted.codeWhy': 'Whoever sees the same code is in the same channel. Compare it at the same time and over another way, on the phone for example: it changes whenever somebody comes or goes.',

  // Managers: keepers in the code and the design.
  'encrypted.keeper': 'Manager',
  'encrypted.keeperWhy': 'Only managers of this channel can add people and repair it. They manage only this channel; it is not a role on the server.',
  'encrypted.keeperMake': 'Make a manager',
  'encrypted.keeperTake': 'No longer a manager',
  'encrypted.keeperAlone': 'Only you manage this channel. Make somebody else a manager too, so that it can go on without you.',
  'encrypted.keeperNone': 'This channel has no manager any more. Nobody new can be added.',
  'encrypted.letIn': 'Add',
  'encrypted.letInWho': 'Add somebody',
  'encrypted.listed': 'Waiting to be added',
  'encrypted.listedWhy': 'They are on the server’s list but have no device in the channel: all their devices are new, or were away for long. Add only people you expect here.',
  'encrypted.listedAdmin': 'On the server’s list for this channel',
  'encrypted.busy': 'Not possible right now: another change to this channel is under way. Try again in a moment.',
  'encrypted.letInWhy': '{name} can read from now on, on all their devices.',
  'encrypted.takeOut': 'Remove',
  'encrypted.takeOutWhy': '{name} can still read what was written so far, but nothing new.',
  'encrypted.leave': 'Leave',
  'encrypted.leaveWhy': 'You can then read nothing here any more, not even what was written so far. Only a manager of this channel can add you again, and even then you will not see the old messages.',
  'encrypted.noDevice': '{name} has no device that can read encrypted channels, and cannot be added yet.',
  'encrypted.full': 'An encrypted channel has room for {people} people with {devices} devices.',

  // Lines in the channel.
  'encrypted.line.letIn': '{name} added {who}',
  'encrypted.line.takenOut': '{who} is no longer in this channel',
  'encrypted.line.device': '{name} uses a new device ({kind})',
  'encrypted.line.deviceGone': 'A device of {name} was removed ({kind})',
  'encrypted.line.keeper': '{name} made {who} a manager',
  'encrypted.line.keeperGone': '{who} no longer manages this channel',
  'encrypted.line.restarted': '{name} restarted this channel’s encryption',

  // What went wrong.
  'encrypted.strangers': 'The server no longer knows what happened here while this device was away. New since then: {names}. Check that this is right before you write.',
  'encrypted.strangersFine': 'That is right',
  'encrypted.broken.setBack': 'The server was set back to an earlier state. Nobody can write here until a manager repairs the channel.',
  'encrypted.broken.rules': 'The server passed on a change that is not allowed. Nobody can write here until a manager repairs the channel.',
  'encrypted.broken.split': 'What the server shows of this channel does not fit what happened in it. Nobody can write here until a manager repairs it.',
  'encrypted.broken.full': 'This channel has changed its keys too often for this device. You can still read what you have. Make a new channel.',
  'encrypted.bad': 'A device of {name} could not follow a change by {who}, and reconnects by itself.',
  'encrypted.badNobody': 'A device of {name} could not follow a change to this channel, and reconnects by itself.',
  'encrypted.repair': 'Repair this channel',
  'encrypted.repairWhy':
    'The channel gets new keys, and the people below are added again. Check who was removed lately: after a backup was put back, they may be on the server’s list again. What could be read so far stays readable.',
  'encrypted.repairWithout': 'Leave {name} out',

  // One's own devices.
  'encrypted.own': 'Your devices',
  'encrypted.ownWhy': 'Each app and each browser you use here counts as a device of its own. At most {count} are possible.',
  'encrypted.ownThis': 'This device',
  'encrypted.ownSeen': 'Last connected {date}',
  'encrypted.ownSince': 'Since {date}',
  'encrypted.ownNew': 'A new device uses your identity: {kind}',
  'encrypted.ownNewWhy': 'If that was not you, somebody has your identity file. Make a new identity, and have a manager of the channel remove the old one.',
  'encrypted.ownRemove': 'Remove device',
  'encrypted.ownRemoveWhy':
    'For a device you no longer use. It does not help against a thief: every device holds your identity and can come back with it. Then you need a new identity.',
  'encrypted.ownGone': 'You removed this device from another one of yours. What it could read stays readable; it gets nothing new.',
  'encrypted.copied': 'This device is in use a second time, perhaps from a backup or a copy, so it has stopped here. What you could read stays readable; nothing new arrives.',
  'encrypted.ownAgain': 'Use this device again',
  'encrypted.ownFull': 'You have {count} devices here, the most there can be. Remove one you no longer use.',
};
