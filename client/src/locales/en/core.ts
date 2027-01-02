// English, the source language. Keys start with `core.`.
export default {
  // The connection to a server
  'core.conn.httpsOnly': 'This page is served over HTTPS and cannot connect to a server without HTTPS.',
  'core.conn.httpsOnlyApp': 'The app connects without HTTPS only to this computer or a network of your own. This server needs an address that starts with https://.',
  'core.conn.badAddress': 'The server address is not valid.',
  'core.conn.unreachable': '{name} cannot be reached. It is tried again every few minutes. If it stays like this, check the address.',
  'core.conn.lostMessage': 'Connection lost before the server confirmed this message.',
  'core.conn.inviteInvalid': 'That invite is not valid (anymore).',
  'core.conn.inviteOnly': 'This server is invite-only.',
  'core.conn.rejectedLogin': 'The server rejected the login.',
  'core.conn.protocolVersion': 'This server speaks protocol v{server}; this client needs v{client}.',
  'core.conn.serverProof': 'The server could not prove its identity. Not connecting.',
  'core.conn.identityChanged':
    'The identity of this server has changed since you last connected. This happens when a server is reinstalled, but it can also mean someone is impersonating it.',
  'core.conn.newServer':
    'No certificate authority vouches for {name}, only its own key does. Whether that is the right key, only you can find out: ask whoever runs the server for its id and compare. If it is another one, someone is in between.',
  'core.conn.newServerId': 'Server id: {id}',
  'core.conn.notVouched':
    'So far this server vouched for its certificate with its own key, and now it does not. Either it moved behind a proxy, or someone is in between and would read along. Ask whoever runs the server before you connect.',
  'core.conn.identityMismatch':
    'This server proved to be one server and then called itself another. No honest server does that, so the connection was ended.',
  'core.conn.notConnected': 'Not connected to the server.',
  'core.conn.noResponse': 'The server did not respond.',
  'core.conn.brokeOff': 'The connection to the server broke off.',

  // Messages
  'core.msg.filesPerMsg_one': 'A message carries at most {count} file.',
  'core.msg.filesPerMsg_other': 'A message carries at most {count} files.',
  'core.msg.metaTooBig': 'Too many files or mentions for one message.',
  'core.msg.sendingFailed': 'Sending failed.',

  // Files and uploads
  'core.file.notLoaded': 'The file could not be loaded.',
  'core.file.notChecked': 'This file is too large to be checked against what its sender signed.',
  'core.file.notSigned': 'This file is not what its sender signed.',
  'core.file.empty': 'This file is empty.',
  'core.file.notAccepted': 'The server did not accept the file.',
  'core.file.disagree': 'The server and this client disagree about the upload.',
  'core.file.interrupted': 'The upload was interrupted. Try again.',
  'core.file.damaged': 'The file was damaged on the way, or is not what was announced. Try again.',
  'core.file.refusedStatus': 'The server refused the upload ({status}).',
  'core.file.noUploads': 'This server takes no uploads.',
  'core.file.tooLarge': 'This file is larger than the {limit} MB this server takes.',

  // Pictures
  'core.picture.type': 'A picture is a PNG, JPEG or GIF file.',
  'core.picture.unreadableFile': 'This file is not a picture the browser can read.',
  'core.picture.gifSize': 'A GIF may be at most {pixels} pixels wide and high.',
  'core.picture.notPrepared': 'The picture could not be prepared.',
  'core.picture.tooLarge': 'The picture is too large: at most {size} KB.',
  'core.picture.notRead': 'The picture could not be read.',
  'core.card.gifShape':
    'A GIF is sent as it is, so it has to fit by itself: at most {width} by {height} pixels, and two to four times as wide as it is high.',
  'core.card.shape': 'This picture is too small to make a wide band of.',

  // Identity files
  'core.identity.notFile': 'This is not a Schatter identity file.',
  'core.identity.damaged': 'The identity file is damaged.',
  'core.identity.newer': 'This identity file is from a newer version of Schatter. Update this one to read it.',
  'core.identity.elsewhere':
    'This file only opens on the computer it was made on: the keyring there has its key. Export the identity there, and import that file here.',
  'core.identity.wrongPassword': 'This password does not open the file.',
  'core.identity.passwordShort': 'A password needs at least 8 characters.',
  'core.identity.passwordLong': 'A password can have at most 256 characters.',
  'core.identity.memory': 'There is not enough memory here to open the file.',

  // The identity is sealed with the system's keyring, and that does not open it
  'core.keyring.title': 'Your identity is locked',
  'core.keyring.whose': '“{name}”, key {key}',
  'core.keyring.locked':
    'Its key is sealed with this system’s keyring, and the keyring is locked. If the system asks for its password, enter it there.',
  'core.keyring.late':
    'Its key is sealed with this system’s keyring, and the keyring has not answered yet. If the system asks for a password, enter it there.',
  'core.keyring.none':
    'Its key is sealed with this system’s keyring, and no keyring answers. Perhaps it is not running yet, or you are logged in as someone else than when it was sealed.',
  'core.keyring.wrong':
    'Its key is sealed with this system’s keyring, and the keyring does not have what opens it. That happens after the keyring was reset, or when the files came here from another computer.',
  'core.keyring.kept': 'Nothing was changed: the sealed identity is still here.',
  'core.keyring.file': 'Use an exported file…',
  'core.keyring.fresh': 'Start as someone new…',
  'core.keyring.freshAsk':
    'To every server the new identity is another person: you are no member there, and some want an invite. The sealed identity is put aside, not deleted.',
  'core.keyring.notKept': 'That could not be stored here, so nothing was changed.',
  'core.keyring.offerTitle': 'Start without this password from now on?',
  'core.keyring.offer': 'This system’s keyring wanted a password before Schatter could open your identity. You can do without it.',
  'core.keyring.freshGo': 'Start as someone new',
  'core.view.failed': 'This part could not be shown: the server sent something it cannot be drawn from.',
  'core.view.again': 'Try again',
  'core.identity.setAsideTitle': 'Your saved identity could not be read',
  'core.identity.held':
    'There is an identity here that could not be read, and no room to put it aside. So it stays as it is, and you are someone new only until you close Schatter: nothing of that is stored. If you exported your identity, make room and import that file in the settings.',
  'core.identity.unkeptTitle': 'Only until you close Schatter',
  'core.identity.session':
    'This browser does not let Schatter store anything. Who you are here is gone once you close or reload this page, unless you export your identity in the settings.',
  'core.identity.nameUnkept': 'There is no room left to store your new name. After the next start your old one is back.',
  'core.start.failed': 'Schatter could not start. Your identity is still stored as it was.',
  'core.identity.setAside':
    'This browser held an identity that could not be read. It was kept as it was, under “{key}” in this site’s storage, and a new identity was made in its place. If you exported your identity, import that file in the settings.',

  // Names of people, channels, groups, sounds and the server
  'core.name.empty': 'A name needs at least one character.',
  'core.name.long': 'This name is too long: at most {max} characters.',
  'core.name.invisible':
    'This name contains a character that cannot be seen, and names may not. Some emoji are several joined by one (a family, a person at work), and some scripts use them.',

  // Days
  'core.day.today': 'Today',
  'core.day.yesterday': 'Yesterday',

  // System notifications
  'core.notify.title': '{author} in {where}',
  'core.notify.inDm': 'a direct message · {server}',
  'core.notify.inChannel': '#{channel} · {server}',
  'core.notify.newMessage': 'New message',
  'core.notify.ephemeral': 'An ephemeral message: open the app to see it before it is gone.',

  // The tab's title while it blinks for attention
  'core.attention.title': 'New activity',

  // Adding a server
  'core.add.notAddress': 'That does not look like a server address or invite link.',
  'core.add.httpsOnly': 'This page is served over HTTPS, so it can only connect to servers that use HTTPS too.',
  'core.add.httpsOnlyApp': 'The app connects without HTTPS only to this computer or a network of your own. Use an address that starts with https://.',

  // Who an access list entry stands for
  'core.acl.deletedGroup': 'a deleted group',
  'core.acl.everyone': 'Everyone',
  'core.acl.guestsUp': 'Everyone, guests included',
  'core.acl.membersUp': 'Members and up',
  'core.guest.refused': 'Guests cannot do that here. A moderator can make you a member.',
  'core.acl.modsUp': 'Moderators and up',
  'core.acl.admins': 'Admins',
  'core.acl.owner': 'The owner',

  // The desktop app's tray: its menu, its tooltip after "Schatter: ", and its note on first closing
  'core.desktop.show': 'Show',
  'core.desktop.mute': 'Mute',
  'core.desktop.deafen': 'Deafen',
  'core.desktop.leave': 'Leave voice',
  'core.desktop.quit': 'Quit',
  'core.desktop.off': 'not in voice',
  'core.desktop.live': 'in voice',
  'core.desktop.muted': 'muted',
  'core.desktop.deaf': 'deafened',
  // What others see of us, after the state and a comma: "Schatter: in voice, camera on"
  'core.desktop.camera': 'camera on',
  'core.desktop.screen': 'screen shared',
  'core.desktop.both': 'camera and screen on',
  'core.desktop.tray': 'Schatter keeps running in the tray. Quit from the tray menu.',
} as const;
