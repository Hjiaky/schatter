# Design: encrypted channels and calls

Status: decided on 2027-01-01 (§13). Packages F (the crate `mls/`), S (the server) and C (the core) of §12 are built; a
server lists `mls` only when it is started with `--trial-encrypted-channels`. Everything is built on the branch
`claude/channel-e2ee` until the operator says otherwise.
The frames as they are: [ARCHITECTURE.md](../ARCHITECTURE.md#encrypted-channels-a-trial). Where
building it showed something to be otherwise than designed, the text here was changed; §10 ("Tried while
building F") says what. Roadmap step 4 in [ARCHITECTURE.md](../ARCHITECTURE.md#roadmap).

Decided by the operator on 2027-01-01 and taken as given here:

- Encryption is chosen when a channel is made, and can never be turned off for that channel.
- New members do not see messages from before they joined; the server cannot search there.
- Whoever shares a screen in an encrypted call may choose, for that share, to send it unencrypted. Sealed
  is the default. So "never turned off" holds for text, voice, cameras and the sound of a share, and not
  for the picture of a screen whose sharer chose otherwise (§8).

## 1. The design in short

An encrypted channel is an MLS group (RFC 9420). Its members are **devices**, each vouched for by
the identity it belongs to. MLS does one thing here: it agrees on a fresh secret each time somebody
comes or goes, and at least once a week. That stretch is an *epoch*. From each epoch's secret come
three keys:

| Key | For | Kept |
|---|---|---|
| text key | messages and edits, later files | by every device, for as long as it wants to read that history |
| live key | ephemeral messages, later games | until the epoch ends, and a minute more |
| call key | voice, screens, cameras, stills (SFrame, RFC 9605) | until the epoch ends, and ten seconds more |

Messages are sealed with the text key by the code direct messages have already
([dm-encryption.md](dm-encryption.md) §4). They stay on the server, sealed, and history is loaded
from there as today. A device keeps a key and the list of readers for each epoch, and no second copy of
the history.

The server orders the changes of a group, hands them out, and checks what can be checked from
outside. It holds no key.

**The one departure from plain MLS.** MLS has messages of its own (`PrivateMessage`), each under a
key that is deleted once used. We do not use them. Each would open once per device, so every client,
the browser too, would have to keep the whole history itself. Whoever steals such a device has the
history all the same. Taking a key out of MLS for one's own use is what its exporter (RFC 9420, §8.5)
is for. What we lose is in §3, what the alternative costs in §13, decision 1.

## 2. Against whom

| Who | Channels today | Encrypted channel |
|---|---|---|
| Whoever reads the database, a backup or the disk | reads everything | who, when, which of nine sizes |
| The operator, or someone who took the server over, watching | reads and hears everything | the same, and who is in a call, who talks when, how large pictures are; and the picture of a screen shared "not encrypted" |
| Such a server, lying | can withhold and reorder, not forge | the same; can also keep people out, cut a group in two that no longer hear each other, and show a *newcomer* a false group (§3) |
| Members not let in; admins and the owner among them | admins read everything | the name of the channel and who is in it |
| Someone who was let in later | reads everything from before | nothing from before |
| Someone who was removed | nothing new from the server | nothing new, even with the server's help, once the removal is committed |
| A stolen identity file, no device | logs in and reads everything | opens nothing that was written; can enrol a device and read on from there, which everyone in the channel sees |
| A stolen device | reads everything | reads what that device could read, and reads on: it holds the identity too, so removing the device does not end it. Only taking the *person* out does, and letting a new identity in |
| Whoever recorded everything and has a quantum computer later | reads what the server kept | nothing, if the hybrid ciphersuite is chosen (decision 5); the signatures could then be forged |
| Whoever serves the page a browser runs | reads everything | reads everything |

## 3. What it does not protect

- **Metadata.** The server sees the channel's name and topic, who is in it with how many devices, who
  writes when, which of nine sizes, what answers what, edits, deletions, reactions with their emoji,
  how far each has read, who is in a call, who watches whom in which size, and sound effects played.
- **The page.** In a browser the program comes from the server. An operator who wants to read can
  serve another one, to one person, once. The apps carry their own. One browser user in a channel is
  enough for such an operator to read all of it, so the list of who can read says which devices are
  browsers.
- **A stolen device**, with the text keys on it: everything since that device joined, where the thief has
  the sealed messages too (the device can fetch them). There is no forward secrecy *between the messages
  a device can still show*. There is for calls and ephemeral messages, by the epoch.
- **A deleted message.** A server that kept the sealed copy, with a device that kept the key, can
  still open it.
- **Withholding.** A server can leave out a message, an edit, a commit. A client cannot tell a message
  that was refused from one that was hidden. Linking each message to the ones before it would show it;
  that belongs to federation (step 5), and is left out here.
- **A forked group.** A server can give two halves of a group different commits. Neither half can then
  open what the other writes, so nothing leaks. If the server passes on a message of the other half, its
  key has another name (§5) and the client says that the group is split. If it holds those back too, each
  half thinks the other silent, and only comparing the code shows it (§4.7).
- **A newcomer's first look.** Whoever joins, a person or a new device of somebody already in, has only
  the server's word that this *is* the channel. A hostile server can build a group of its own out of
  people's public key packages and one puppet. The joiner sees who let them in and who can read; the
  puppet is on that list, and the code differs from everyone else's. Nobody is warned unless they look.
- **Who is who.** That an identity belongs to a person is, as everywhere in Schatter, for the two to
  compare.
- **Sound played again.** A server can record sealed sound and pictures. Each call begins with a new key
  and a receiver takes each frame once (§8), so another call's do not open. What is left: within one call,
  to somebody who came later or whose page was loaded again, and over several calls if the server keeps
  saying that a call is still going, or refuses the commit.
- **A message put in between.** Somebody removed, together with the server, can still write under an old
  epoch they were in. Such a message is not taken as new, and in the history only where the epochs still
  rise with the order of the messages. Between two old ones it can stand.
- **Voices inside the group.** In a call everyone has the same call key. A member who works together
  with the server could send sound under another member's name. SFrame does not sign. Messages are
  signed, so there it cannot happen.
- **A silent listener.** Who may join a call has its key. A member together with the server could listen
  without being shown in the call (decision 7).
- It cannot be denied: messages carry their author's signature, as everywhere.

## 4. Groups

### 4.1 A device is the member

One identity file is used on several devices today. Two devices cannot share one place in an MLS
group, since each step would make the other's state wrong. So each installation makes a signing key of
its own for each server and has its identity vouch for it:

`schatter-device-v1\n{server_id}\n{device key, hex}\n{kind}\n{ts}`, signed by the identity;
`kind` is `web`, `desktop`, `native`, `android` or `bot`.

Identity, kind, time and that signature are the device's MLS credential (`BasicCredential`), so every
member checks them without asking the server. The identity key itself is never an MLS key. Each browser
profile is a device; so is the same browser after its storage was cleared.

- **Listing.** The server lists a person's own devices in the settings, with when each was last
  connected. Who is in a channel is read from the group itself, never from the server's list.
- **Enrolling.** A device states itself when it first connects to a server that lists the feature, and
  leaves one *key package*: a public key by which it can be added while it is offline. One each, marked
  as last resort, so there is no stock that someone could use up. It is replaced after it was used and
  every 30 days; the private half of the last one is kept for a welcome on its way, until the server
  says that none waits, and for 7 days at most: whoever has it opens an old welcome again, and with it the
  ephemeral messages since. Once it is gone the device need not make fresh keys for that: the key of its leaf,
  which it still has, opens the path secrets of later commits, but an epoch comes out of those *and* the init
  secret of the epoch before, and the first of these was in the welcome alone and is deleted. The library takes none that is valid for longer than 12 weeks. So whoever was away for longer than that, and is
  let in meanwhile, is not in with that device; it joins by itself if another of theirs is in.
- **A copy of a device** (a copied browser profile, a restored disk) is not a second one: two programs with one
  key would take each other's place without end. Whoever sees a group changed with its own key, and not by
  itself, gives way and begins as a new device; it keeps what it can read. At most once in 24 hours for a
  server: a second time it stops and leaves it to its person, or a lying server could renew devices without end.
- **Every own device is told** of a new one: "A new device uses your identity: Firefox".
- **Removing** is for a device that is no longer used: the identity signs
  `schatter-device-del-v1\n{server_id}\n{device key}\n{ts}`, the server takes it from its list and asks each
  group to remove it (4.4). One that did not connect for 90 days goes by itself.
- **A stolen device or identity file** is not met by this. Every device holds the identity, so a thief can
  enrol another device and join again. The remedy is a new identity: a keeper takes the old person out and
  lets the new one in. Was the person a keeper, it takes another keeper. The dialog for removing a device
  says so.
- **Bounds:** 10 devices a person. The eleventh is refused, and the settings say which to remove.
- **The kind is the device's own word.** A hostile program can call itself `native`. `web` warns; its
  absence proves nothing.

### 4.2 Who is let in

An encrypted channel has a list of **people**, up to 100 (`MAX_ACL_SUBJECTS` today), and no roles or
groups. And it has **keepers**: whoever made it, and whom a keeper names. The list of keepers stands in
the group's own state (a GroupContext extension), so a server cannot change it.

**Only a keeper's device can add a new person**, and every client checks that by itself. This is the
rule that keeps the server out: adding someone takes a press by a person, on a device that holds the
keys. A server that says "this one may read now" is not believed. Adding a further device of somebody
who is in already needs no keeper: the identity's signature says whose it is.

The keeper's press is the signed action of today (`acl_set`, with the whole list of `u:{id}` as it is to be)
and the commit, in one request. Somebody whose clients are all too old has no key package and cannot be let in;
the dialog says so.

- **Everyone sees it.** "Olivia let Mo in", "Mo uses a new device (Android)" and "Ada was removed" are
  lines in the channel, made by each client from the commits. They are not messages of the server.
- **No keeper left** (banned, gone): the channel goes on, nobody new comes in, and it cannot be restarted
  (4.5). Clients remind a single keeper to name a second one.
- **On the list, but no device left** (the last one was removed, or 90 days away): not in the group any
  more, so their next device cannot join by itself. Keepers see them as waiting and let them in again with
  a press.
- **Admins and the owner** see the channel in the list, its name and who is on it. They can delete it,
  take people out, and set who of those inside may write, attach or speak. They cannot read it and cannot
  let themselves in (decision 4). Today `App::allowed` gives them everything, with one `View` for the row
  and for what is written. Here the server needs two answers: who may *see* the row (the list, admins,
  the owner), and who may *read* (the list alone): messages, history, commits, files, the call.
- **An admin's removal is the server's word.** The action is signed, but that its signer is an admin only
  the server says. A server could so have people taken out. It could also just stop serving them.
- **Moderators** who are in moderate as today: a deletion names an id. Outside they see nothing.
- **Guests** cannot be let in. Being vouched for comes first.
- **Bots** are let in like people, have a device like people, and are marked in the list of who can
  read. Whoever runs the bot reads along; the dialog says that.

### 4.3 How a device gets in

Two ways, both standard MLS:

- **Added** (Add and Welcome). A keeper lets a person in: all their devices are added at once, by their
  key packages, and may be offline. They can read from that moment, whenever they come back. A welcome needs
  the tree of its own epoch, so the server keeps that with it, once for each commit that adds.
- **By itself** (external commit). A new device of somebody who is in, or one that lost its state,
  takes the group's public state from the server and joins without waiting for anyone. Other clients
  take it only if the identity is in the group already. If the device key was in before, its old place
  goes in the same step.

### 4.4 Who commits, and when

A *commit* is the only change there is. Standing proposals, pre-shared keys and everything else MLS
could do are refused by the server and by each client. A commit holds additions, removals, a change of
keepers, or nothing but fresh keys. Any member device can make one.

| Reason | Who |
|---|---|
| let in, take out, name a keeper | the keeper who pressed |
| taken off the list by an admin, kicked, banned, left, device removed, 90 days away | one device the server asks (`mls_due`, with the signed action), then another after 10 seconds |
| new device, lost state | that device |
| the epoch is older than 7 days and somebody writes | the writer, before the message |
| a call begins | whoever is first in it |
| a device's own keys are older than 30 days | that device, on connecting, after a random wait of up to an hour, or before it writes |

**A removal holds at once at the server**: it sends that person nothing more from the same moment, as
today. The keys follow with the commit. Until then the server takes no message in that channel. A client
that has seen the signed removal holds to that by itself: it commits before it writes, whatever the server
says later. If nobody is online, nothing new is written either. Only a hostile server that hides the
removal from everyone could let that person read on.

**Commits at the same time.** Each names the epoch it starts from. The server takes the first and
refuses the others with `mls_stale`. Their makers take the one that won, look whether theirs is still
needed, and try again after a random wait.

**Messages.** The server takes a message only under the current epoch, else `mls_stale`. The client
seals it again and sends it again, with no word to the person. So nothing is ever written under a key
that somebody already removed has. Clients hold the server to it. They keep who was in the group in each
epoch, and take a message only if its author was in at the epoch it names. A new message under an older
epoch than their own is refused, and in the history one whose epoch is lower than that of a message before
it (generation first, then epoch).

**Weeks offline.** The device stays in the group. The server keeps the commits of 90 days, at most 500
a channel and 16 MB. The device goes through them in order, gets each epoch's text key and reads what
it missed. Past that it joins again by itself, and the time between stays closed to it (4.5). It says so.

### 4.5 When a group is broken

A member can send a commit that nobody else can take, or one that is good for some and bad for others.
The server cannot see either. Of 8917 bytes of a commit, each damaged once, it refused 8821 and took 96
(§10, E3): those are the confirmation and the membership tag, which only a member can check. What a commit
holds for each member is sealed to them, and the server cannot open it. A client that cannot take a
commit says so with `mls_bad`, and the channel names who sent it, since a commit is signed.

- **Some cannot follow.** Each joins again by itself (4.3). Up to 199 devices may want that at once, and
  each time changes the epoch for the others. So the server lets them in one at a time: it gives the
  group's state to the first in line, and to the next when that one's commit came or after 5 seconds. At
  200 that takes some minutes, and a quarter of an hour at worst.
- **Nobody can follow.** That mends itself in the same way, one after the other: whoever joins by itself needs
  the public state alone, and that is sound, or the server had not taken the commit.
- **The server is behind, or passes on what nobody may do: a keeper restarts the group.** The keeper's client
  makes a new group for the same channel, with itself alone in it, and signs
  `schatter-group-v1\n{server_id}\n{channel_id}\n{generation}\n{hash of the group's public state}`.
  Once the server has taken it, the client lets the others in again with ordinary commits, by their key
  packages: whoever was in its own last good state, not who is on the server's list, and without whoever it
  saw removed since or the keeper leaves out. Other keepers are named anew. Who is offline finds a welcome.
  Clients take a restart only from somebody who was a keeper in the last state they hold, and only with a
  higher generation, by 1000 at most. It need not be the next one: a server that was set back may be behind by more than one.
  Then they follow the new group's commits from its beginning, and go in only where those lead. Text keys
  from before stay. Without a keeper there is no restart, only a new channel.

**Where the server no longer has the commits** since a device's last state, the device cannot follow to what it
is offered, and a hostile server could say so at any time to show it a group of its own. So the device joins,
names who is new to it, and writes nothing until its person says that this is right. Until then it lets nobody in
either, and who is new stays so, however often the server says that commits were lost.

**What is lost.** Whoever joins again never gets the text keys of the epochs in between: messages written
meanwhile stay closed on that device, for good. Later such keys can be handed on (§7).

A restart is also how a group moves to another ciphersuite or past a break in the library's format.

**After a backup of the server was put back**, the server is behind its clients: its groups are at an
older epoch, and people removed since are on its lists again. A client that is ahead of the server's epoch
stops writing, says "the server was set back", and offers a keeper the restart, which makes the group and
the server's list what the keeper's device has. The operator's guide needs the line: *after restoring a
backup, every encrypted channel waits for one of its keepers to restart it; look at who was removed
since.* What was written since the backup is gone from the server, as in every channel.

### 4.6 Never in the clear

**The id says it.** Channels made until now have ids of 24 hex digits, as conversations have. An encrypted
channel has **32**, chosen by its maker. A client treats such an id as encrypted whatever else a server
says of it, and never any other id. The server never takes an id of a deleted one again. It keeps those,
10 000 at most, and past that makes no more encrypted channels.

**The rule at the exit.** That the server refuses something protects from no hostile server. So every
client, from stage 1, looks at each frame last of all, where it leaves (`Vault::guard` in the core, `send`
in the web client): a frame that names a 32-digit id goes out only if its kind is on a short list, and
where it carries content, only sealed. What is not on the list does not go: in stage 1 no file, no game,
no title, and no joining of a call. Later, media leaves only through SFrame, and comes in only so. There is
one exception: the picture of a screen that its sharer chose, by a press, to send in the clear (§8). The rule
in F is worded with it from the start.

**A channel that goes missing.** A server can still show *another* channel with the same name, and its
head does not say "Encrypted". So a device remembers the encrypted channels it holds state for. If one is
no longer listed and no signed deletion or removal was seen, the client says so at the top of the list
until it is dismissed, and keeps its keys.

The group's id is `{server_id}{channel_id}{generation}`, so a group counts nowhere else.

### 4.7 What is shown

A lock at the channel in the list. "Encrypted" in its head, which opens **Who can read this**: people
with their devices, keepers, bots and browsers marked. Who is on it is read from the group. The *names*
and pictures beside the identities are the server's, as everywhere, so the start of each key stands there
too; that somebody uses no browser is their own word (4.1). Below it a code of 30 digits
(from MLS's `epoch_authenticator`): two people who see the same code are in the same group. It changes with
every epoch, so the two have to look at the same time, and again after somebody came. At the
beginning: "You can read from here on." Where nothing can be opened, that is said, and nothing else is
shown instead.

## 5. A message

As for direct messages, with `enc` 2 and the epoch beside it:

- `meta` outside is `{"enc":2,"g":1,"ep":17,"k":"…"}` (generation, epoch, name of the key), with `re` where
  it answers something.
- **The key's name** is `MLS-Exporter("schatter-text-name-v1", "", 16)`, in hex. XChaCha20-Poly1305 alone
  does not say under which key something was sealed. With the name in what is signed, a client opens only
  what was sealed under the key it has, and sees a message of a split group for what it is.
- `content` is the base64 of `nonce (24) | sealed`, XChaCha20-Poly1305 under the epoch's text key. Inside
  are the same length, inner meta, text and padding to one of the same nine sizes.
- **An edit** is sealed under a key of its own: HKDF-SHA256 over the text key of the message's epoch and
  that of the current one, one after the other, with the info `schatter-ch-edit-key-v1`, server and channel.
  `meta` names both (`og` and `oep`, generation and epoch, beside `g` and `ep`: a restart may lie between).
  Someone let in later lacks the first key, someone removed the second. They are always the message's own,
  also at the tenth edit.
- Bound to it: `schatter-ch-msg-v1` (or `-edit-`, `-eph-`, `-still-`), server, channel, generation,
  epoch, author, message id; in an edit `og` and `oep` as well.
- The author's **identity** signs what is on the wire, `schatter-msg-v2`, as with every message. One key
  for everybody says nothing about who wrote; the signature does.
- The text key is `MLS-Exporter("schatter-text-v1", "", 32)`, the live key the same with
  `schatter-live-v1`.

The nonce is random, so a device restored from a backup, or a profile copied, repeats none. With MLS's
own messages that would be a danger of its own.

## 6. What is different in such a channel

"Later" means: not in the first stage. Until then no client sends it there (§4.6), and the server refuses
it.

| | How | Notes |
|---|---|---|
| Text, a bot's commands | sealed | |
| Edits | sealed anew, under two epochs' keys (§5) | closed to those who joined after the message, also if the server sends it |
| Deletions | in the clear, signed | as today; moderators need not read |
| Replies | which message: in the clear | the quote comes from the opened message |
| Reactions | in the clear, with the emoji | as in direct messages; the server goes on counting (decision 9) |
| Mentions, `@all`, `@here` | inside | see below |
| Notifications | made by the client after opening | nothing arrives while no client is open, as today |
| Unread marks | in the clear | by `seq`, as today |
| Files and thumbnails | later, sealed | each under a random key that stands inside the message; names, types and thumbnails inside too. The server sees a size, filled up to the next 16 kB, or to a hundredth of a large file |
| File browser | later, from opened messages | the server lists sizes and dates only; no folders |
| Films and sound in the chat | later | opened as a whole first: up to 100 MB play, larger ones can be saved |
| Ephemeral messages | sealed with the live key | files of theirs as in conversations |
| Stills of cameras | sealed with the call key | the server can no longer check that it is a JPEG: the receiver does |
| Title of a screen share | not available | the server would read it |
| Soundboard | in the clear | the sounds are the server's own; played by the client beside the call |
| Games | later | what is played can be sealed with the live key; who sits where stays visible |
| Search | none at the server | what a client has loaded can be searched there, should that be built |
| Audit log | in the clear, as today | made, deleted, people added and removed, keepers; never a text |
| Name, topic | in the clear | the dialog says so |
| `send`, `react`, `attach`, `speak`, `share` | the server's lists, as today | a matter of order, not of secrecy |

**Mentions** go inside because they say who is meant. The server then cannot count them, so a client does:
on connecting it loads what is unread in encrypted channels, the newest 200 messages of each and 2000 in
all, and shows "200+" past that. In a browser opening one message takes 0.008 ms and checking one signature
1.9 ms (measured with the client's own libraries). So for counting alone, all are opened and only those
that name the person are checked, before they count. 2000 messages are about 1 MB and a few hundredths of
a second; checking all of them would take 4 seconds. `@all` cannot be checked by the server either. A
client takes it only from a keeper, a moderator and above, by the roles it knows.

**Old clients.** A connection without a device is not told of these channels at all.

**A person who joined later** is sent nothing older than the `seq` at their joining, by the server, as
for guests (`join_seq`, here for each channel). The keys would hold without it. It saves showing a wall
of closed messages.

## 7. Keys and history on the client

| Client | Where the group's state and the text keys lie | Sealed on the disk |
|---|---|---|
| Web | IndexedDB, in a worker; one tab at a time changes it (Web Locks) | no, like the identity |
| Desktop | the same, in the app's own storage | by the system's keyring, as far as the identity is |
| Native | files beside its settings | the same |
| Android | the app's files, left out of backups | with the Keystore key, as the identity |

A member's state in a group of 100 devices is 1 MB, of 200 it is 2 MB. With each text key lies who was in
the group then, written anew only where that changed: 3 kB at most. State is written before the server is
told, and a commit under way is kept, so that a crash between the two is made good at the next start.

- **A browser forgets.** Cleared storage, private windows and, by what is reported, Safari after seven
  days without a visit (§10) take the keys along. The device comes back as a new one and sees nothing
  from before. The web client asks for lasting storage (`navigator.storage.persist`) and says at the
  beginning of an encrypted channel that the apps keep their history and a browser may not.
- **A second device** sees what is written from when it was enrolled. It can be given more: an older
  device of the same person is asked "Your new device (Firefox) has no history. Give it?", with a code
  of 6 digits on both. On a yes it sends its text keys, sealed to the new device's key package through
  the server. That never happens by itself: a thief with the identity file could enrol a device, and
  the old one would hand over everything. It is a stage of its own (decision 2).
- **Keys missed** by joining again (§4.5) can be handed on in the same stage, by any member's device and
  without a press: it looks in its own record whether the one who asks was in the group in that epoch.
- **All devices lost** means the history is gone, for good. An identity file does not bring it back. That
  is the price of the server not having it, and must be said when a channel is made.
- **What is deleted when.** Live and call keys go with their epoch, the group's old states with each
  commit. Who leaves a channel by their own press loses all of it at once. What *others* did, a removal or
  a deletion of the channel, takes the group's state at once and the text keys after 30 days: otherwise a
  server could have histories destroyed by a word, and who is let in again would have lost theirs.
- **Forgetting on purpose**, "keep history for 30 days / a year / always", would cost little. Left out at
  first.

## 8. Voice, screens, cameras

A later stage: today's unencrypted streaming is improved first, then encrypted text channels are built.

**Keys.** SFrame's base key is `MLS-Exporter("SFrame 1.0 Base Key", "", 16)`, as RFC 9605 §5.2 says;
suite `AES_128_GCM_SHA256_128`, which every browser has in WebCrypto. The key id (64 bits) holds the low
8 bits of the epoch, the sender's place in the group (16 bits), and 40 random bits drawn anew for each
call. A key and a salt follow from the whole id.

The random bits (the *context*) matter. A page that is loaded again in the same epoch starts counting its
frames from zero. Without them it would use the same key and nonce twice, which breaks GCM. All tracks of
a device share one counter.

**Each frame once.** SFrame leaves it to us that nothing is played twice. Every call begins with a commit,
so with a new key. Besides, a receiver keeps the last 1024 counts of each sender and drops what it had or
what is older. Once a sender comes with a new context, the one before is closed until the epoch ends; 64
contexts a sender in one epoch, and no more are taken. What remains is in §3.

**Whose voice it is.** A receiver takes a frame only if the place in its key id belongs to the person
the server says the track is of. So a server cannot put one member's voice under another's name.

**Coming and going.** Who comes into or leaves the *call* changes no key: they may be in the channel
either way. Who comes into or leaves the *channel* does. Then a sender goes over to the new key two
seconds after it has it, and receivers hold the old one for ten more. Somebody removed is cut off by the
server at once, as today.

**On the wire.** A whole frame is sealed before it is cut into packets:
`first bytes in the clear | SFrame header | sealed | tag`. Bound to it are the clear bytes and what it is
(voice, screen, its sound, camera), so a server cannot pass one off as another.

| | In the clear | Why |
|---|---|---|
| Opus | nothing | |
| VP8 | 10 bytes of a whole picture, 1 of any other | the server and the browser read from it that a picture is whole, and how large |

**What the server still does.** Everything: it reads only headers that stay in the clear. Choosing
sizes, asking for whole pictures, numbering VP8 on, resending lost packets and measuring the line are
unchanged. E5 ran sealed voice and a sealed screen in two sizes through the server of today without
touching it.

**Talking gives itself away.** The audio level stays in the packet's header, and the server sees who
talks. Worse, the size of Opus packets follows the speech. RFC 6562 cites work that recognised known
phrases from sizes alone (with another codec, Speex). So voice in an encrypted call is sent at a constant
bit rate (`cbr=1`). Pauses stay pauses.

**Cost.** About 28 bytes a frame, so 11 kbit/s on each voice, next to nothing on pictures.

**Codecs.** Sealed pictures are VP8 and nothing else: one clear byte, no escaping, every step tried. H.264
would need more (E6).

**A share in the clear.** Whoever shares a screen can choose "not encrypted" for it, and then it may use
what today's streaming uses, H.264 and the graphics card. That is a stopgap until sealed H.264 exists.

- **Only the picture of a screen**, for one share. Voice, cameras and the sound of the share stay sealed.
  The choice is never remembered, there is no setting for it, and nothing a server sends makes it or
  suggests it. It is the one exception at the exit (§4.6), and only the sharer's press opens it.
- **A statement** says so to the others: signed by the sharer's identity and sealed with the live key,
  `schatter-share-clear-v1\n{server_id}\n{channel_id}\n{generation}\n{epoch}\n{key id of their voice}\n{ts}`.
  The key id names the call. It is sent again every 20 seconds and when the epoch changes. A receiver
  draws unsealed pictures of that person only for 60 seconds after one that holds, by its own clock, and
  takes only one with a later `ts` than the last.
- **Two paths.** "Encrypted" stands only on pictures that opened under the sharer's key id. An unsealed one
  is never drawn there, only on a tile that says "Not encrypted: the server can see this picture and could
  replace it", for the sharer too.
- **What is left.** That sentence is meant as it stands: the pictures are not signed. A server can show
  others under that name while the share runs and up to a minute after it, and for somebody new in the call
  as long as it has recorded statements to play, always under that mark.

**To be measured**, to tune this stage and not as a condition for it: VP8 on the processor at 1080p60,
1080p30 and 720p60 beside a running game, in Electron and the native client; the same in two sizes; a
change of key during a share; what sealed H.264 still lacks after E6 and E7.

| Claim | Verified 2027-01-01 | Only assumed |
|---|---|---|
| Chromium | 159: VP8 in two sizes and Opus, through the server | `cbr=1` with the transform; the window of counts |
| Electron | 44 (Chromium 152): VP8, page to page | inside our app |
| Firefox, Safari | the interface is there from Firefox 117 and Safari 15.4 (browser-compat-data); Chromium from 141 | that it works: neither was to be had here. Key ids and sizes need trying on real ones |
| str0m, core | the core's own tests send VP8-shaped noise through the server | core to browser with real SFrame |
| Android | | its voice is the core's and watching uses the system's decoders, after opening |

No browser has SFrame built in, by what was found; the script in a worker is the way. Chromium does not
have `generateKeyFrame` in the transform (browser-compat-data); we do not need it, the server asks the
encoder by RTCP as today. A browser without `RTCRtpScriptTransform` cannot join an encrypted call and
says so. Reading works there.

## 9. The server's part

New frames, all behind the feature `mls`. As they are, with what came while building (`mls_hello`, which says
which device a connection is, and `mls_packages`), they stand in
[ARCHITECTURE.md](../ARCHITECTURE.md#encrypted-channels-a-trial):

| From a client | What | Checked |
|---|---|---|
| `mls_device {key, kind, ts, sig, package}` | states a device, replaces its key package | signature, form, one suite, package made by that key, 10 a person |
| `mls_device_del {key, ts, sig}` | removes one of one's own | signature, own |
| `mls_group {channel}` | answered with the public state, for joining, one device at a time (§4.5) | may read it |
| `mls_log {channel, from}` | the commits since an epoch, in pages | may read it |
| `mls_commit {channel, generation, epoch, commit, info, welcome?, act?}` | the next epoch | below |
| `mls_restart {channel, generation, state, sig, act?}` | a new group for the channel (§4.5) | by a keeper of the group there is, who is alone in it; generation higher, by 1000 at most |
| `share_clear {channel, data}` | the sealed statement of a share in the clear (§8), passed on to the call | size, shares a screen there, 5 at once and one every 10 seconds |
| `mls_bad {channel, generation, epoch, hash}` | "I cannot take this commit" | the hash is of a commit it keeps; once a device and commit; shown to keepers |

To clients: `mls_commit`, `mls_welcome`, `mls_due` (with the signed action behind it), `mls_stale`,
`mls_device` (to one's own devices), `share_clear`. `channel_create` gets `enc: 2`, the id, and the first group state, in
one signed action.

**The server follows each group from outside** (OpenMLS's `PublicGroup`): members' public keys, no
secrets. That lets it hand a joiner the public state, so that no client has to upload half a megabyte at
each change, and lets it refuse most of what would break a group. For a commit it checks:

1. size, form, suite, that it is for the current epoch, and its signature;
2. that it holds only what §4.4 allows;
3. that a new person is added by a keeper, is on the list, and no guest;
4. that whoever joins by themselves is in already, or comes back in their own place;
5. that whoever is removed is off the list, a device of the committer, gone for 90 days, or removed by a
   keeper;
6. that the keepers are changed by a keeper and are in the group. One exception: a removal takes the
   removed person off that list too, whoever commits it, even if nobody is left on it;
7. that the group stays within its bounds;
8. that the group info sent along is for the same epoch and has the same confirmation tag;
9. that it has a reason: one that adds, removes and changes nothing is taken only if one is due by §4.4
   (the server knows the age of the epoch, of each device's keys, and who is first in a call).

Rules 2, 3, 4, 6 and 7 are **one function in a shared crate**, which every client runs as well. So the
server's check is a courtesy to honest clients, and a hostile server gets past none of them.

**Bounds**

| | Most | Why this |
|---|---|---|
| devices in a group | 200 (100 people) | a key change right after everyone was added is 248 kB at 200, and a frame holds 265 kB. At 500 it is 605 kB |
| devices added in a commit | 32, without a key change of its own | 88 kB, and a welcome of 40 kB |
| encrypted channels on a server | 50 | |
| commits kept | 500, 90 days, 16 MB a channel | a commit is 9 to 20 kB in a settled group |
| welcomes waiting | one for each device and channel, 90 days; their trees count towards the 16 MB | past that the oldest go, and that device joins by itself |
| commits that let in, take out or are due | 20 at once and one every 10 seconds, a member | each costs the server about 10 ms at 200 devices, up to 36 ms right after everyone was added, and everyone else as much |
| commits for joining by oneself or beginning a call | 5 at once and one every 10 minutes, a member | or one member alone pushes the log past 500 and cuts off who is offline: at this rate that takes three days, and ten hours with commits of 256 kB, 64 of which are the 16 MB. If a call's is refused, it goes on with the key there is |
| `mls_device`, `mls_device_del` | 10 at once and 10 a day each, a member, key packages among them | each new device joins groups, each removed one makes others commit |
| `mls_bad` | 5 at once and one a minute, a member | keepers are told |
| `mls_group`, `mls_log` | the budget for history, by bytes | a joiner's state is 0.55 MB at 200 |

**What a hostile member can do**, and the answer:

- Send commits without need: refused, or paid from the budget. Each is named in the channel; a keeper takes
  them out.
- Send a commit that some or all cannot take: §4.5. It stops the channel until they have joined again or a
  keeper restarted it, and costs those who rejoin the messages in between. That is the strongest thing
  left, and is not prevented, only mended.
- Read, keep and pass on everything. No encryption changes that.
- Claim `mls_bad`: a hint to keepers, no more.
- Attack the parser: see the risks in §14.

`mls_due` goes to one device at a time. A client that ignores it costs 10 seconds.

## 10. What was tried

Throwaway code on 2027-01-01: Linux, 4 cores, OpenMLS 0.10.0 with its RustCrypto provider, suite
`MLS_128_MLKEM768X25519_AES256GCM_SHA384_Ed25519`. Each timing is one run, good for the order of size.

**E1. Sizes and times, native** (optimised for speed; "settled": everyone has committed once)

| Devices | 10 | 100 | 200 | 500 |
|---|---|---|---|---|
| a key package | 2.7 kB | 2.7 kB | 2.7 kB | 2.7 kB |
| public state, settled | 26 kB | 274 kB | 551 kB | 1.4 MB |
| key change, nobody else has committed yet | 17 kB | 128 kB | 248 kB | 605 kB |
| key change, settled | 9 kB | 16 kB | 19 kB | 21 kB |
| a member takes it, settled | 1.3 ms | 6 ms | 11 ms | 28 ms |
| the server takes it, settled | 0.7 ms | 5 ms | 10 ms | 27 ms |
| joining by itself | 3 ms | 21 ms | 43 ms | 106 ms |
| state of a member | 0.12 MB | 1.0 MB | 2.0 MB | 5.1 MB |

Without the post-quantum part, at 100 devices: public state 36 kB, key change 8.8 kB and settled 1.2 kB,
taken in 1 ms. So it costs about seven to fifteen times the bytes, and both are small beside one picture.

**E2. In the browser** (WASM, optimised for size, Chromium 159). 1.39 MB, 566 kB with gzip, 431 kB with
brotli. The client's whole JavaScript is 347 kB with gzip today, so this must load only when a server has
encrypted channels. It loads in 33 ms. At 100 devices a member takes a join in 16 ms, and joining costs
50 ms: two to three times the native time. The program in E2 also held test code and the server's half; a
real one may be smaller.

**E3. What a server can check.** Each byte of a commit damaged once, in a group of 10: 96 of 8917 copies
were taken, all of them damaged in the last 97 bytes. A member refused every one of the 96.

**E4. The rules can be enforced from outside.** A server-side group read our own extension (the keepers),
who committed, how many were added, and who was removed. 32 devices in one commit without a path: 88 kB.
A device that lost its state and kept its key came back by an external commit, its old place went, and
both sides had the same exported key.

**E5. Sealed media through the server of today**, unchanged: three Chromium pages with the real client, a
worker put in from outside. Sealed Opus was heard, a sealed VP8 screen was seen (178 of 178 pictures), and
changing between 720 and 360 lines three times worked. A page without the key got 720 pictures and showed
none, and heard nothing. One clear byte of an ordinary VP8 picture was as good as three. Sealing took
0.08 ms a frame. The worker used SFrame's shape, not its key schedule.

**E6. H.264**, page to page. With 3 clear bytes and escaping: 140 of 140 (Chromium), 141 of 141
(Electron). Without escaping: 138 of 139, and 55 of 138 in Electron, as chance had it. With only the
header byte clear: 2 of 139. So both are needed. Not in the first calls (§8).

**E7. The core and the server with H.264 shaped like that**: 22 of 22 pictures, byte for byte.

**Not tried:** Firefox, Safari, a phone, a graphics card's encoder, Windows, a group living for weeks, and
many people committing at once over a bad line.

**Tried while building F**, with the code that stays (`mls/src/proofs.rs`, `mls/tests/channels.rs`):

- **The restart**, after a server was set back to a backup with somebody on it who had been removed: the others
  are in again and agree, the removed one is not, and cannot come in by itself. Also with a member offline
  meanwhile, and with the keeper's program ended right after it was sent.
- **199 devices joining again**, one after the other, in a group of 200: 45 seconds of computing in all, for
  the server, the joiners and a few who follow. The first commits are the largest, 249 kB, and fit a frame,
  with little to spare.
- **A commit good for some and bad for others**, and one that is bad for everybody but its maker. The server
  takes both. Whoever cannot follow keeps its last state, comes in again, and all have the same key. That
  works without a restart in both, which §4.5 had not expected.
- **The library asks for the keepers' extension** to stand in the group's required capabilities, or it lets
  nobody change it. So that stands in every group, and the rules hold it fixed.
- **Built with S**, over real connections (`server/tests/protocol/encrypted.rs`): an `acl_set` names who stays, so
  a device now reads from it who goes, where it had looked for the name of who goes. A signed list of a
  hundred people is 7 kB, more than an action had room for. A device that was taken out has to be shown by
  whom, or it takes the channel for one that a server hides: hence the frame `mls_gone`. And a server that says
  where a group stands to a device that is just reading the log makes it ask twice.
- **WebAssembly:** 2.0 MB, 672 kB with gzip, more than in E2: it has the whole state machine in it, and keeps
  its checks for overflow. It is built for WASI and needs no tool and no glue of JavaScript's. Built in
  another folder with another home it has the same bytes.

## 11. Libraries

Read from crates.io, npm and the packages' own sources on 2027-01-01.

| | OpenMLS 0.10.0 | mls-rs 0.58.2 | ts-mls 2.1.0 |
|---|---|---|---|
| Licence | MIT | Apache-2.0 or MIT | MIT |
| Last release | 2026-12-22 | 2026-12-19 | 2026-12-30 |
| Made by | Phoenix R&D, Cryspen and others | AWS Labs | one person, by its repository |
| Outside audit | SRLabs for the Sovereign Tech Agency, begun October 2025: 8 findings, 1 high; fixed but for one of low rank, its makers say | "not yet … a full security audit" (its README) | "not … a formal security audit" (its README) |
| Browser | yes, E2 | yes, with a WebCrypto provider | it is JavaScript |
| X25519 with ML-KEM-768 | in the RustCrypto provider, which runs in the browser too | only with `aws-lc`, a C library; ids from the private range | several suites, ids from the private range |
| Following a group from outside | yes (`PublicGroup`), E4 | yes (feature `external_client`), not tried | not looked at |

**Recommended: OpenMLS**, in Rust everywhere: server, core (and so native and Android), and as WASM in
the web client. It is the only one of the three with an outside audit, and the only one seen here to do
the hybrid suite in both Rust and a browser from one source. Two implementations would have to agree on
every byte of a young standard.

What speaks against it, and has to be planned for:

- **It moves.** 0.10 broke formats of the post-quantum suites against 0.9. Its next version changes the
  interface again. Pin one exact version; a move is a change of its own, with a test that old state opens.
- **Advisories.** Seven on its page since September 2025. The ones that matter here: a tag that was not
  checked in full (high, February 2026), and nested input that ends the *process* (high, October 2026).
  0.10.0 has the fix by its changelog. The server has to be fuzzed with this before it is opened (§12, H).
- **The audit** began before the post-quantum suites we would use were written in their present form. Take
  them as not audited.
- **Three things to know.** It reads the system's clock to stamp a state, which nothing here uses. It works on
  the threads of `rayon`. And a debug build ends the program where a message is cut off (`tls_codec` 0.5.0); a
  release build does not, and the workspace turns that assertion off.
- **Its feature for these suites** names an optional storage on SQLite, and with it a second SQLite that Cargo
  cannot put beside the server's. An empty crate stands in for it (`third_party/openmls_sqlite_storage`).
- It needs Rust 1.94; the workspace said 1.89, `native/` and `android/` 1.95. The library and that version
  go once, in F, into every lock file that has the core or the server in it: the root's, `native/`,
  `android/rust` and the fuzz and attack crates.

**The post-quantum suite is a draft.** `draft-ietf-mls-pq-ciphersuites` was at revision 07 on 1 November
2026 and with the responsible area director since the 15th. OpenMLS 0.10.0 uses the numbers of revision
08, ours being `0x0011`; so its source says, and so does the draft's own repository. They may change once more. What travels says `enc: 2` and not the suite's number, and a restart (§4.5)
moves a group over.

**SFrame:** the crate `sframe` 2.1.1 (MIT or Apache-2.0, 2026-12-13, has MLS key ids) in the core; in the
browser about a hundred lines on WebCrypto. The same test vectors hold both, those of the RFC among them.
No audit of the crate was found.

**WASM in the repository.** The games' modules lie there built. For code that holds keys that is not good
enough: CI has to build it from the source and compare.

Read in the original while building F: RFC 9420 (exporter §8.5, epoch authenticators §8.7, external commits
§12.4.3.2, key packages used again §16.8), from the working group's repository, as was the draft; OpenMLS and
its crates as published. "Last resort" is no extension of the RFC but of `draft-ietf-mls-extensions`; the
RFC only allows such use. OpenMLS's page of advisories could not be opened again; its changelog names three
that 0.10.0 fixes, the nested input among them.

Sources that could not be opened from here, and of which what is said comes from search results:
[RFC 9605](https://www.rfc-editor.org/info/rfc9605/),
[the audit report](https://blog.openmls.tech/SRL-OpenMLS_security_assurance_assessment.pdf),
[RFC 6562](https://www.rfc-editor.org/rfc/rfc6562.html),
[Safari's seven days](https://webkit.org/blog/10218/full-third-party-cookie-blocking-and-more/).
Read directly: [OpenMLS's advisories](https://github.com/openmls/openmls/security/advisories), its
changelog, the READMEs, and [browser-compat-data](https://github.com/mdn/browser-compat-data).

**Direct messages later (`enc: 2`).** A conversation becomes a group of both people's devices, both of
them keepers, with everything above. It starts when both have a device with a key package; until then
`enc: 1` goes on. Key packages are why that works while the other one is offline. What was written under
`enc: 1` stays readable with the identity. What a device remembers of whom it writes to sealed gets the
number of the form, and never goes back. The price is that a new device then has no history of its
conversations, which today it has. So this comes last, after history can be handed on (§7).

## 12. Packages

**F comes first and alone.** It holds what all others would otherwise argue about or build twice. **Built.**
The server in memory is `schatter_mls::testing`, behind the feature `testing`. SFrame was left to V.

| | Package | Holds | Needs |
|---|---|---|---|
| **F** | Foundation | the crate `mls/`, with no network, files or clock of its own: device credentials; the rules of §9; **the state machine** (keep, follow, commit, join again, restart), which takes frames and time and gives back frames, keys and what to store; the keys and their names, the edit's key; sealing (moved out of `core/src/dm.rs`, used by both); the exit's list of frames (§4.6); the restart's format; the interface to a store; the WASM build. Also the strings in `proto/`, the frames of §9 in ARCHITECTURE.md, the words in `client/src/locales`, the lock files, CI for the WASM. **Published vectors** for bytes and for the rules: commits with whether each is allowed. A small server in memory, which its own tests need | decisions |
| **S** | Server. **Built**, for text | devices, groups, log, welcomes, `mls_due`, the line for joining again, budgets, "see" and "read", `enc: 2` in messages, a schema version | F |
| **C** | Core | the state machine in a session; the exit in `Vault::guard`; `Handle::say` and history as with conversations; a store on disk | F; merged after S |
| **W** | Web and desktop | the same machine from WASM, in a worker; the exit in `send`; IndexedDB; the interface | F; merged after S |
| **N** | Native | interface, sealing the store | C |
| **A** | Android | interface, Keystore, its door to the core | C |
| **H** | Hostile tests, fuzzing | `protocol.rs`, `hostile.rs`, `damaged.rs`, `e2e/hostile.mjs`, the exit in both clients; fuzz targets for commits, welcomes, group infos and sealed messages; a server that forks, holds back, swaps, replays and is set back | F; grows with S, C, W |
| **V** | Calls, later | SFrame in `mls/`, the web worker and the core; stills, constant bit rate, the window of counts, the share in the clear; then native and Android | stage 1 |

**The seams.** Between all: the crate `mls/` and its vectors. Between clients and server: the frames of §9.
Between core and native or Android: a channel has a state (`Open`, `Waiting`, `Closed`, `Broken`), a list
of readers, and messages that come with `Seal` as they do in conversations; neither sees MLS. For V: "the
call key for this channel", and a notice when it changes.

**Order.** F is merged before anything else starts. Then S, C, W and H side by side, C and W against F's
server in memory. S is merged before C and W, and both are tested against it once more. N and A begin
against C's interface and are merged after it. The server lists the feature `mls` only when

- S, C, W, N, A and H are in, so that nobody can make a channel that some of our own clients cannot open;
- CI has a test that takes a group of the last pinned OpenMLS version, with its stored state, through a
  restart into the next one, and every message opens on both sides of it.

**Stages.** Before all of them, and apart from this design: today's unencrypted streaming is improved.

1. **Text.** Encrypted *text* channels in all clients: let in, take out, devices, messages, edits, replies,
   reactions, deletions, mentions, ephemeral text, restart. This is the smallest that is useful alone.
   An encrypted voice channel cannot be made yet, since a channel could not change later.
2. **Files**, then handing on history and missed keys.
3. **Calls.** Encrypted voice channels, in one piece: voice, cameras, stills, screens in VP8, and the share
   in the clear. Voice without screens is not worth a stage.
4. Games, and direct messages with `enc: 2`.

## 13. Decisions for the operator

**Decided on 2027-01-01, each as recommended:** 1a, 2a (and b in stage 2), 3a, 4a, 5a, 6a, 7a for the later
calls, 8 as it stands, 9a, 10 (100 people, 200 devices), 11a: shown as "trial" until somebody from outside has
reviewed it. What the choices were is kept below.

1. **How messages are locked.**
   a) One key for each stretch of time, kept on the devices; messages stay on the server, locked.
   b) A key for each message, deleted after use, as Signal does; each device keeps its own copy of all
   messages. *(b)* protects better where a device is stolen after messages were deleted from it. It needs
   a store of messages in four clients, and a browser that forgets loses everything for good.
   **Recommended: a.**
2. **A second device of your own.** a) Sees only what is written from then on. b) Can be given the older
   history by your first device, after a yes and a code. c) Gets it by itself; then a stolen identity file
   is enough to read everything. **Recommended: a at first, b in stage 2.** In any case: a stolen device
   cannot be shut out by removing it. That person needs a new identity, and a keeper to let it in.
3. **Who lets people in.** a) Only named *keepers*, one person at a time, up to 100 people; a server that
   was taken over cannot slip anybody in. Keepers are needed for more than that: only they can repair a
   broken channel, and one without any is replaced by a new one. b) Roles and groups as in other channels,
   let in by themselves; comfortable, but then the server decides who reads. **Recommended: a.**
4. **Admins.** a) See the name and who is in it, can delete it and take people out, cannot read. That
   somebody is an admin is the server's word, so a server that was taken over can have people taken out.
   b) Are always in, as today; then "encrypted" means less than it says. **Recommended: a.**
5. **Against a future quantum computer.** a) From the start, by a standard that is nearly done: keys may
   have to be set up anew once, by a press. b) The finished standard without it now, and change later; what
   was recorded until then could be opened one day. **Recommended: a.**
6. **Browsers.** a) Allowed, and marked (by their own word) in who can read. b) Not allowed, only the apps;
   safer against an operator who swaps the page, and locks out whoever has no app. **Recommended: a.**
7. **Who could listen to a call** (calls come later; this can wait). a) Whoever is in the channel has the
   key of its calls; a member together with a hostile server could listen unseen. b) Every call has keys
   of its own, made anew as people come and go; whoever listens is shown, but joining takes longer and
   more can go wrong. **Recommended: a, and b later if it is missed.**
8. **Sharing a screen unencrypted in an encrypted call.** Decided: the sharer's choice, for each share,
   sealed by default (§8).
9. **Reactions.** a) Visible to the server, as in direct messages. b) Hidden too; the server could not
   count them, and every client would have to. **Recommended: a.**
10. **Size.** 100 people with 200 devices for each encrypted channel. More is possible and needs another
    way to send large changes. **Recommended: 100.**
11. **When to call it secure.** a) Shown as "trial" until someone from outside has looked at it. b) No
    such word. **Recommended: a.** The review costs money or a favour; §14 says what it should cover.

## 14. Risks, and what an outside reviewer should look at

The largest risks, in this order:

1. **People who cannot read.** Most failures will not be broken cryptography but a lost state, a missed
   commit, a browser that forgot. Losing all devices loses the history. One state machine for all clients
   makes this smaller, and makes a mistake in it everybody's.
2. **OpenMLS in the server** reads hostile input. A flaw there can end the process for everyone, where
   our own rule says that no input may. Bounds on size before it, fuzzing, and a switch to turn the
   feature off are needed before it is opened.
3. **One member can stop a group**, or cut some out of a stretch of its history (§4.5). Joining again and the
   restart were tried in one process with a server in memory, not over a network with real people.
4. **The post-quantum suite** is a draft, in code that was not audited as far as we know.
5. **The browser** stays the weakest place, and looks the same as the others.

A reviewer should look at:

- the step away from MLS's own messages: one exported key for a whole epoch, kept; the key's name as the
  answer to XChaCha20-Poly1305 not committing to its key; the edit's key out of two epochs;
- the outer signature by the identity beside the device's in MLS, and whether the two can be played
  against each other;
- the device statement as credential: replay, a device removed and stated again, time;
- joining by external commit, and the rule that only an identity already in may do so;
- the keepers' rule and the restart: whether an old keeper, an old generation or a backup can be used
  against a group;
- the exit rule, and whether anything with content gets past it;
- what a newcomer can be shown (§3), and whether the list and the code are enough in practice;
- SFrame with clear bytes in front, the key id with its random part, the counter over several tracks, what
  can still be replayed, and the signed share in the clear;
- what is deleted when: live and call keys, old states in IndexedDB, copies in memory and on disk.

## 15. Left out, and why

- **MLS's own messages**, standing proposals, pre-shared keys, sub-groups: not needed (§1, §4.4).
- **A stock of one-time key packages.** One that is replaced is enough at this size. Until it is replaced,
  someone who steals a device can open welcomes sent to it in that time.
- **Roles and groups as lists**, guests, more than 100 people: decision 3.
- **Turning an existing channel into an encrypted one.** What was written lies on the server. Make a new
  one and delete the old.
- **Detecting messages held back**, and a public log of devices (key transparency): with federation.
- **Hiding who talks to whom**: another system altogether.
- **Post-quantum signatures**: the identity would have to change first (ARCHITECTURE, "Encryption").
