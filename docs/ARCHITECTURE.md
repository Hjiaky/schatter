# Schatter architecture

Schatter aims to combine what makes TeamSpeak good (own your server, own your
identity, voice that is simply there and fast) with what makes Discord good
(text, history, many communities in one client, joining by link) — as free
software, with no third party anywhere, and a path towards working even when
the network is hostile.

This document describes what exists today, why it is shaped the way it is, and
where it is going. Sections marked **planned** are not implemented.

## Principles

1. **You are a key, not an account.** A user is an Ed25519 key pair generated
   on their device. There is no registration, e-mail or password, and no
   server can take an identity away. The same identity works on every server.
2. **A server is a key, not a domain.** A server's id is its public key.
   Addresses (domains, IPs, later onion or mesh addresses) are just ways to
   reach it.
3. **Authors sign what they say.** Every message carries its author's
   signature. Servers order and store messages but cannot forge or alter them.
   This is the property federation and mesh relaying are built on.
4. **One binary, one data directory, one port number.** The server is a single
   executable containing the web client and its own HTTPS, storing everything
   in one data directory (a SQLite file, and the files people attach to
   messages next to it), listening on one port number (TCP for the app, UDP
   for voice).
5. **Nothing phones home.** No telemetry, no CDN, no external fonts, no STUN
   or TURN service operated by someone else.
6. **The server trusts no client.** The code is public, so the client in this
   repository is one of many, and some of the others will be wrong or
   hostile. Whatever arrives is checked, bounded and paid for on the server,
   as if nothing had checked it before. See
   [Clients are not trusted](#clients-are-not-trusted).

## Components

```
            browser / desktop client (client/, Svelte + TypeScript)
              │  WebSocket, JSON (signalling, text, presence)
              │  WebRTC, Opus over SRTP on one UDP port (voice)
              ▼
  ┌──────────────────────────── schatter (server/, Rust) ──────────────────┐
  │ lib.rs    start: data directory, claim link, the loops that run on     │
  │ config.rs   start flags and environment variables, checked at start    │
  │ limits.rs   connections and HTTP requests per address, timeouts        │
  │ web.rs    embedded client, /ws upgrade, /api/info, pictures, files     │
  │ desktop.rs  desktop app packages from data/desktop (scanned at start)  │
  │ proto.rs  every frame of the protocol, the features, the fixed limits  │
  │ ws.rs     handshake, request dispatch, permissions, every check        │
  │ panel.rs  the check of a bot's panel in a message's meta               │
  │ command.rs  a bot's list of commands, and a command a message runs     │
  │ budget.rs what one member may ask for in a given time                  │
  │ cases.rs  cases: the dice, and the time in voice that earns them       │
  │ app.rs    sessions, presence, voice membership, broadcast              │
  │ ephemeral.rs  ephemeral messages on their way through, kept by none    │
  │ tables.rs who sits at which table (games), in memory only              │
  │ voice.rs  SFU: forwards Opus packets between participants (str0m)      │
  │ db.rs     SQLite: members, channels, messages, invites                 │
  │ files.rs  uploaded files on disk, named by the hash of their content   │
  │ media.rs  which format a picture or a sound is, without decoding it    │
  │ tls.rs    built-in HTTPS: ACME, own or self-signed certificates        │
  │ auth.rs   keys, signatures, the exact byte strings that get signed     │
  └────────────────────────────────────────────────────────────────────────┘
```

Beside them, in Rust: `proto/` (`schatter-proto`) holds what both sides must
agree on byte for byte, the strings that get signed, and the server takes
them from there; `core/` (`schatter-core`) is the core of a client that is
not a browser. See [The Rust core](#the-rust-core). `bots/example` is a
small bot on the core (see [Panels](#panels)), and `bots/assistant` one
that answers by a language model (see [The assistant](#the-assistant)).

The client holds the user's key, a list of servers, and one connection per
server. All servers are connected at once; one identity spans them. How it
looks (the mark, the design rules, tokens, themes, and the checks that hold
them) is in [`docs/design/identity.md`](design/identity.md).

## Languages

The client speaks English and German; English is the source. The words live in
`client/src/locales/<language>/<area>.ts`, one flat table of `key: text` for each
part of the app (`chat`, `settings`, …; `common` holds words every part uses),
and `client/src/lib/i18n.svelte.ts` looks them up:

- `t('chat.send')`, with `{name}` placeholders filled from a second argument;
- `tn('chat.reactions', n)` for counted things, from the keys `…_one`,
  `…_other` and whatever forms a language counts with (`Intl.PluralRules`);
- `<T k="…">` (`components/T.svelte`) for a sentence with markup inside it: the
  text names the place (`Read <link>the rules</link> first.`) and the caller
  gives a snippet of that name. A translation can move the link; no text is
  ever read as HTML.

The language is a setting (`language`: an id, or `system` for the first of the
browser's languages there are words for, else English). It changes while the
app runs: `t` reads reactive state, so a text is looked up where it is shown
and tables in code hold keys, not texts. Dates, numbers and plurals follow the
chosen language, not the browser's.

`node client/scripts/i18n.check.mjs` (part of `pnpm --dir client check`) holds
it together: every language has the keys of English with the same placeholders
and tags and every plural form it needs; every key is used; and no words stand
in markup outside `t` (an exception is written where it is, with its reason:
`<!-- i18n-check: an address, not words -->`). A wrong key is a type error.

To add a language: copy `locales/en` to `locales/<id>`, translate the texts,
type each table like `locales/de/*.ts`, and add it to `LOCALES` and `TABLES`
in `i18n.svelte.ts`. The check says what is missing.

What is not translated:

- **What a server says.** An `error` carries a `code` and an English `message`
  written by the server, which does not know the reader's language; the client
  shows the message as it came. Translating these needs a code for every
  distinct message, which is a protocol change.
- What people wrote: names, messages, channel and group names, reasons.
- The desktop shell before the page has loaded. After that the page hands the
  shell its few words (`setWords`: tray menu, tooltip), checked like everything
  else the page sends.
- The specimen page (`/#specimen`), which exists in a development build only.

## Protocol v1

JSON text frames over a WebSocket at `/ws`; every frame is an object tagged by
`t`. The authoritative definition is [`server/src/proto.rs`](../server/src/proto.rs).

### Handshake

```
client                                   server
  hello {nonce: Nc}              ─────▶
                                 ◀─────  challenge {v, server, nonce: Ns, sig}
  auth {user, sig, name, host,   ─────▶
        invite?, claim?}
                                 ◀─────  ready {me, server, channels, members, voice,
                                                prefs, groups, dms, blocked, dm_open,
                                                soundboard, file_key, storage?,
                                                cases, cases_group?}
                                          or error {code, message}
```

- `server` is the same object in `challenge`, in `ready` and at `/api/info`:
  the server's id and name, whether it is open, its version, its `features`
  and the `limits` a client has to keep to.
- `ready` is everything this member may see, and no more: the channels they
  may view, the members, who is in voice, their own notification settings
  (`prefs`), the groups, their conversations that have messages (`dms`), whom
  they blocked, whether others may start a conversation with them
  (`dm_open`), the sounds their role may play (`soundboard`), the key that
  goes into the address of every file they fetch (`file_key`), for
  admins, how much room the files take and how much there is (`storage`),
  and what they have of cases (`cases`) with the group that earns them
  (`cases_group`; see [Cards and cases](#cards-and-cases)).
- `challenge.sig` is the server's signature over
  `schatter-server-v1\n{Nc}\n{Ns}`. The client verifies it and pins the server
  id for that address (trust on first use); a changed id is refused. The web
  client takes a server nonce of 32 bytes in lower-case hex only, as the
  server takes the client's.
- `auth.sig` is the user's signature over
  `schatter-auth-v1\n{server_id}\n{host}\n{Ns}`, where `host` is the address the
  client believes it is talking to. With `--public-url` or `--domain` set,
  the server only accepts its own host (with several domains, each of them),
  so a rogue server cannot relay a login to another one.
- New identities need an invite code unless the server is `--open`. On first
  start the server prints a one-time claim link; whoever opens it becomes the
  owner (TeamSpeak's privilege key, as a link).

### Messages

The author signs `schatter-msg-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{content}`.
`msg_id` is chosen by the client (and doubles as an idempotency key), `ts` is
the author's clock. The server verifies the signature, assigns a strictly
increasing `seq` (ordering) and a receive time, stores and broadcasts the
message with the signature attached. Clients verify signatures again on
receipt, so a compromised or malicious server can withhold or reorder messages
but not put words in anyone's mouth.

A message may carry `meta`: a compact JSON string with structured data next to
the text (what it replies to, `re`; whom it pings, `at`, `all`, `here`;
which files it carries and where, `files`, `dir`; from a bot, a panel,
`ui`: see [Panels](#panels); and a command for a bot, `cmd`, which then
stands alone: see [Commands](#commands)). It is then
signed as `schatter-msg-v2\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{meta}\n{content}`
and stored and passed on byte for byte, so no rules for canonical JSON are
needed.

Every signed string is lines, and only the field that comes last, the text,
may hold a line break. That holds on both sides. Whoever signs refuses a line
break in any field before the text, and the server takes none there (a
carriage return counts: to a JSON parser it is white space in `meta`, to
whoever checks it is a line break). Whoever checks a signature holds what a
server handed over to the same (`verify` in the Rust core, `signedText` in
the web client) before the signature counts, and the web client also holds each
number to a whole number, since nothing says what type a field arrives as.
The Rust core holds the other fields to what a server takes from a sender
as well: an id to the form of an id, a time to the range a sender may name.
Without the second half a server could move the first lines of a text into
`meta`, or into the id and the time: the bytes that were signed stay the
same and say something else.

A message is shown in the channel it was signed for and no other: a page of
history holds only messages of the channel it was asked for. A conversation
is known by the id its two people give it (`dm_channel_id`); one that a
server lists under another id is not taken, so a channel cannot be shown as a
conversation. A notification shows a text under its author's name before
anyone has opened the channel, so nothing is announced that its author did
not sign. The web client acts on nothing a message says before its
signature holds: a notification, an entry behind the bell and a mention
count come only from a message that verified, in a channel the server
listed, from someone not blocked.

The same holds for what happens to a message afterwards. An edit is signed by
the author (`schatter-edit-v1`, same fields) and replaces text and signature;
the earlier text is not kept. A deletion is signed by whoever deletes
(`schatter-del-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}`) and leaves a
tombstone, so the id stays taken and the original cannot be replayed. The
web client checks that signature against `by`; a deletion that does not
hold does not take back a message that verified. Who may delete is the
server's call: the client does not judge whether `by` was allowed to. A
reaction is signed by the reactor
(`schatter-react-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{+|-}\n{emoji}`).
A server can still withhold any of these or show an older signed state; it
cannot invent one. For reactions that holds for what the client has counted
itself: the counts that come with history are the server's word, and the
client shows them as unchecked until it has fetched the signed reactions of
the messages on screen (`reactions_get`) and counted those. That answer holds
the oldest 2000 reactions of a message, and says when there are more.
Neither the Rust core nor the web client takes an edit older than the one it holds, but
a page of history replaces what it holds with whatever signed version the
page brings, so after a reload an older one can be shown (Known gaps).

A poke asks one person for their attention (feature `poke`): `poke {to, id,
ts, text, sig}`, signed as
`schatter-poke-v1\n{server_id}\n{to}\n{id}\n{ts}\n{text}`, where `text` is
one line of at most 100 characters and may be empty. Naming `to` keeps a
server from handing one person's poke to another. The server checks it like
a message, passes it to every connection of `to` as `poke {from, id, ts,
text, sig}` and answers the sender with `poked {id}`. It is not stored, not
logged and told to nobody else. Only someone online can be poked; a
receiver who blocked the sender is not reached, and the sender is told it
cannot be delivered, as with a message. Whoever takes no new conversations
(`dm_policy` `nobody`) takes pokes only from people they already have one
with: a poke carries words like a message. The text keeps what belongs to
writing (joiners, direction marks) and nothing that turns it around. The client rings twice, shows the
poke until it is dismissed and, with the window in the background, sends a
system notification.

The web client lists what was meant for its person behind a bell in the
header: messages that mention them and direct messages that arrived while
they looked elsewhere, pokes, and reactions of others to their messages. The
list is the client's own and asks the server for nothing: it is made of
frames every client gets anyway (a `reaction` goes to whoever may view the
channel, signed by who gave it) and kept in browser storage, at most 100
entries (past that, the server with the most entries loses its oldest, so
that one server cannot push the others off), read back strictly
(`client/src/lib/inbox.ts`). Whose a message is,
the client knows from the messages it has seen of its own (sent from any of
its devices, or loaded with history), the last 500 for each server, also
kept in browser storage. A reaction it watched happen is listed as read; one
taken back leaves the list; a channel set to notify about nothing lists
nothing. Opening the channel reads what was said there, not reactions. "Mark
all as read" also reads the channels with unread mentions in the list, with
`read` as opening them would. A system notification for a reaction is a
setting of its own, off until chosen. What happened while no client was open
is not on the list (Known gaps). Removing a server forgets what the browser
kept for it.

Formatting (bold, italic, code, quotes, spoilers) is a matter of display only:
the client parses the text into a tree and renders elements, never HTML.
Anyone can write a message, so its parse is linear in its length, and one
message makes at most 100 formatted pieces (links, mentions, code, bold,
italic, spoilers); the rest is text. Both clients read it by the same
rules: whitespace is Unicode's White_Space; an address starts at a word
start, ends at whitespace, one of ``<>"'` `` or a direction control, and
drops trailing punctuation; it is taken whole before marks are looked for.
The web client draws a link left to right apart from the text around it,
so a direction override cannot turn it around, and shows a host that is
not plain ASCII as the browser goes to it (`xn--…`). Colours a server
gives (groups, sounds) go into a style only as `#rrggbb`.

### Ephemeral messages

An ephemeral message (feature `eph`) goes to whoever may see the channel and
is connected at that moment, and is kept by nobody: not in the database, not
on disk, not in browser storage. It is for what should not lie around: a
password, a key, a document passed from hand to hand.

```
sender                     server                          everyone here now
  eph {channel, id, ts,  ─▶  checks, signature,  ────────▶  eph {e}
       ttl, content,         who may see it now
       meta?, sig}       ◀─  eph_sent {id, to, relay}
  eph_piece {id, file,   ─▶  hashes, passes on   ────────▶  eph_piece {…}
             at, data}   ◀─  eph_ack {id}        (when they have caught up)
  …                          eph_end {id, reason} ───────▶  (if it breaks off)
```

- The author signs
  `schatter-eph-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{ttl}\n{meta}\n{content}`.
  `meta` is empty or `{"files":[{n, s, h, m, sp?}]}` and nothing else, so
  each file is signed by its SHA-256 along with the text. `ttl` is how long
  the author wants it shown, 10 seconds to a day.
- The server checks it like a message, and refuses one whose `ts` is more
  than ten minutes from its own clock, and hands it to the connections that
  may see the channel now, except those of people who blocked the author.
  The sending connection is answered with `eph_sent`: how many other people
  may see the channel and are connected, counting any who blocked the author
  (they are handed nothing, and the author is not told who they are), and
  whether its files are awaited. Whoever connects later gets
  nothing; the same id sent again is passed on again, since there is nothing
  it could be a duplicate of. A recipient shows a message once all the same
  (by author and id, for as long as it would count as of now), and for no
  longer than until then: the server holds the signed message meanwhile and
  could hand it out again.
- Files follow in pieces of 192 kB (the last of a file as short as it
  is: in pieces of a byte, a small file would be a frame to everyone for
  every byte; a shorter piece is refused), at most 8 MB in all, in order.
  Files are passed on only for someone else: when the only recipients are
  the sender's own other connections, `relay` is false, no transfer is
  opened, and those connections are told `eph_end` `nobody` at once.
  The server hashes each file as it passes and passes on each piece to those
  of the recipients who still may see the channel; the next piece waits for
  `eph_ack`, which comes once every recipient has less than 1 MB unread, or
  after 15 seconds, when those still behind are left out; a connection
  with 4 MB unread, half of what ends one, is sent no further piece of
  any transfer, however many senders there are (`eph_end`
  `behind`). A transfer ends with its sender's connection, with a cancel
  (`eph_cancel`), after 30 seconds without a piece, after 15 minutes, past
  its first minute when it moves less than 4 kB a second (`stalled`), when
  a piece costs more of the sender's budget than is left (`stalled`), when
  the bytes are not those signed, and when nobody is left to receive it. In
  a conversation files can be sent this way, which they cannot be as
  messages, because nothing is stored.
- The web client checks the signature, the time (an `eph` signed more than
  ten minutes ago plus its `ttl`, or more than ten minutes ahead, is
  dropped; one that was dismissed or ran out is not shown again while it
  could still count as fresh, and one handed out late is shown for what is
  left of its time: a server cannot hand one out again), the files'
  hashes, and holds at most 64 MB of incoming files, 128 MB of files in all,
  200 messages and 20 from any one author. It keeps everything in
  the tab's memory, counts the time down, and forgets it when the time is up,
  when it is dismissed, or when the page is reloaded. A notification for one
  never says what it says: the system keeps notifications longer.
- The Rust core checks the same before it passes one on: a signature that
  does not hold is reported as forged, one from another time is dropped
  (`ephemeral::fresh`), and a session passes each on once. It says until
  when one is to be shown, `ttl` from when it was signed and never longer
  than `ttl` from now (`ephemeral::until`), and remembers across sessions
  which were taken, for as long as a server could hand them out again
  (`ephemeral::Seen`, 4096 at most). It reads the list of files strictly
  and puts files together from their pieces, in order, within their
  signed sizes and 8 MB, checking each against its hash
  (`ephemeral::Incoming`). The native client holds them in memory like
  the web client (64 MB on their way in, 128 MB of whole files, 200
  messages a server), counts the time down from when the author signed
  it, shows each once while it runs even if a server passes it on again,
  writes a file only where the person saves it, and is written in with
  Ctrl+E.

### Actions

Whatever changes the server itself — creating a channel, an invite, a role,
leaving — is stated the same way: an `act` frame with a compact JSON string
signed as `schatter-act-v1\n{server_id}\n{act_id}\n{ts}\n{act}`. The server
checks the signature and the actor's authority and writes the action to an
audit log in the same transaction as its effect. The log can therefore be
verified by every admin and cannot attribute an action to someone who did not
take it.

An entry is the actor's when a signature in it checks: the action's own,
or, for a moderator's deletion (`message_delete`, logged with `sig: null`),
the deletion signature it carries, made at the entry's time
(`verify::audit` in the Rust core). An entry with no signature at all is
the server's word alone: the native client shows it as such, in the
colour of a warning, never like a signed one; the web client says "not
signed" in the same quiet style as "signed".

Clients from before `act` sent unsigned frames for the same things
(`channel_create`, `channel_delete`, `server_rename`, `invite_create`,
`set_role`); the server knows them and refuses them. One part of the server
is still changed without a signature: its picture and the sound slots
(owner, `set_icon`, `sound_slots`) and the soundboard (admin, `sound_add`,
`sound_update`, `sound_delete`). The server writes each such change to the
audit log in the same transaction, with no signature at all (`sig: null`,
the server's word alone), under whoever sent the frame and with no channel,
so admins see it and moderators do not; the kinds are `icon`,
`sound_slots`, `sound_add`, `sound_update` and `sound_delete`, none of them
an action a signed `act` can name. What changes nothing writes nothing.
Apart from these, a connection alone, however it was come by, carries no
authority over the server: that takes the key (see Known gaps 10).

### Who may see what

Authority is a fixed ladder (owner, admin, moderator, member) and one rule: act
only on someone below you. Audience is per channel: for each thing one can do
there (view, send, react, speak, …) either the default applies or a list names
exactly who may, by person, by group or by role. A channel can be made with
its list of who may view it (`channel_create` with `view`), so that it is
never there for anyone else, not even between making and closing it. Lists only allow; there is no
deny. Owner and admins always may, because they could add themselves anyway —
a channel is private from other members, never from the people running the
server. One function decides every request, and frames that belong to a
channel go only to sessions whose user may view it. When what someone may see
changes, the server sends them `ready` again and the client rebuilds from it.

A direct message is a channel with exactly two members and an id derived from
the server's and their keys. It is the one place where owner and admins do not
get in: no frame carries its content to anyone else, and moderation tools do
not reach into it. It is still stored in plain text on the server, and the
client says so where the conversation starts; that changes with end-to-end
encryption (step 4).

Either of the two can put the conversation away for themselves (`dm_archive`,
feature `archive`). The server keeps it with their membership of the
conversation, as the `seq` of the newest message they had of it at that
moment (the client names it, and the server lets it be no later than the
newest message the conversation has), so it adds no row and follows the
person to their other devices; only those are told, with a `dm` frame, and
only when something changed. A conversation counts as archived for as long as
nothing newer than that mark is in it (`dm.archived` against `dm.last_seq`):
a message from either side brings it back without the server writing
anything, one that crossed with the request included.

### Versions

The schema version lives in SQLite's `user_version`. A binary migrates an
older database when it starts and refuses a newer one, so the previous binary
does not start on a migrated database. Before migrating a database that holds
anything, the server copies it to `schatter.db.pre-v{n}` next to it (`n` is
the version it migrates to; an existing copy is kept). Going back means
stopping the server, putting that copy in the place of `schatter.db` (and
removing `schatter.db-wal` and `schatter.db-shm`, should they be left over)
and starting the previous binary; what was written after the migration is
lost. A stored value that an older binary would misread (a new role, say)
comes with a new schema version, even if no table changes, so that the older
binary refuses the database: version 16 marks that the role `regular` may be
stored. Version 17 adds the mark of a bot (see [Roles](#roles)), version 18
who stated it and when, and invites for bots, which an older binary would
take for plain ones (see [Bots](#bots)); version 19 the panels kept at the
top of a channel (see [Panels](#panels)); version 20 the lists of commands
bots declare (see [Commands](#commands)).
A server lists its
capabilities in `features` (in `/api/info` and the handshake) and a client
offers only what is listed, because one client talks to servers of many
versions. To test a client against an older server there is an option that
is not in the help, `--only-features` (names separated by commas, or
`none`): the server then lists only those, and says so at start. A name
that is not one of its features, or `desktop`, stops it from starting, so
a typing error cannot leave a test testing nothing; `native` is listed by
a server that has native packages but is not taken there, so a server
under the option never lists it. It says less and does the same,
so it is not an older server: a request for something it did not list is
answered as ever, and the unsigned frames from before `act` stay refused.
`e2e/older.mjs` therefore tells from the frames a page sends whether the
client kept to the list. Next to them, `limits` says what the server holds everyone to, so
that no client has to have it compiled in: the characters of a message and
the bytes of its `meta`, of the names of people, channels and the server,
of a topic and of a reason, the sizes of pictures, uploads and their
pieces, the files a message carries, the bit rate of a screen share, the
files of an ephemeral message and their pieces, and what holds for cards
and cases.

The web client knows which build it is: the commit, which `git archive` writes
into `client/build-id` (a checkout asks git; a build with neither is told apart
by its time). The build writes the same value into `build.txt` next to the
client, and the server passes it on as `build` in `/api/info`. A page asks the
server it came from at the start, whenever a connection comes up and every five
minutes; a different value means the server now serves another client, and the
page offers a reload. The settings show version and build.

### Tables

A table is the relay games are played through
([design/games-proposal.md](design/games-proposal.md) §4.4): a set of
connections, at most one per member, bound to one channel, that pass
opaque bytes to each other through the server. It lives in memory only.

```
client → table_join  {id, channel}       sits down; makes the table if there is none
client → table_leave {id}
client → table_send  {id, data}          data: base64, 1 to 4096 bytes decoded
server → table       {id, channel, users}
server → table_data  {id, from, data}
```

- `id` is chosen by whoever makes the table (`valid_id`, as message ids).
  It names a table within its channel: the same id in another channel is
  another table, so whether an id is in use where one cannot see makes no
  difference. A member sits at one table of an id at most, so that
  `table_leave` and `table_send`, which name only the id, name one table.
  Joining from another connection of the same member moves the seat there.
- `table` goes to everyone at the table when who sits there changes, in
  the order they sat down. A connection that is no longer at the table
  (it left, was taken off, the seat moved away from it, tables were
  switched off) is sent the table with `users` empty: for it, the table is
  over. The last one out ends the table.
- `table_data` goes to everyone at the table, the sender included, so
  that all of them have one order, which games played in lockstep need.
  `from` is the server's word. Nothing is stored; nothing about what the
  bytes mean is known here.
- Refusals: `tables_off`, `not_found` (a channel that is not there or one
  the member may not see, a table they do not sit at, or an id at which
  they already sit in another channel, all in the same words), `full`,
  `rate_limited`, `bad_request`, `timed_out`. A member who is timed out is
  taken off every table before the refusal.

Tables are switched on and off by the owner or an admin, with a signed
action (`{"k":"tables","on":true}`); the setting is kept in the database
and written to the audit log with it, and a new server has tables off.
`features` lists `table` while they are on and `table_switch` while they
can be switched, so every client learns of a change from the `server`
frame that follows it. Switching off ends every table at once. The
operator can keep them off whatever the setting says (`--no-tables`).

What the bytes are is the client's business. Both clients' games seal
each message (`schatter-game-v1`, signed by the player's identity,
numbered per sender) and post an invitation as an ordinary message whose
`meta` carries `{"game": {"v", "name", "wasm", "table", "channel",
"seats"}}`, so that a client without games shows its text. The web client
and the native client sit at the same tables and play the same modules.

There are two games, each a module built from its directory under
`games/` and committed where both clients take it from: pool
(`games/pool`, for two) and Schrottdrift (`games/schrottdrift`, artillery
turn by turn, for two to eight). An invitation names the game, the hash of
its module and how many play; a client offers to join only where it has a
game of that name with those bytes that takes that many, and only in the
channel of its table: one in a message of another channel shows its text
and no way to join. The game
starts once that many sit at the table: the first the server named, in the
order they sat down, are the seats, and whoever comes after watches. Each
client keeps the list of its games in one place (`client/src/lib/game/
games.ts`, `GAMES` in `native/src/play.rs`), and the Games button has a
row for each: a game more is a module, a line in each list and its words.

The web client's host (`client/src/lib/game/`) runs that module, the same
bytes as the native client's (`games/pool/build.sh --check` compares the
two copies), on the browser's own engine in a dedicated worker: a file of
the client build, as the page's content security policy asks. The six
imports are in TypeScript (`runtime.ts`) with the native host's ends but
one: a browser has no fuel, so the worker tells the page it is there every
250 ms, and the page ends a worker it has not heard from for 3 s, and the
game with it. What the imports do is counted in the native host's units of
fuel all the same (`ENDS` in `runtime.ts`), and a call whose imports come
to more than 20 million is stopped. Memory is held before the module runs:
one memory, at most 256 pages to start with, its maximum set to 256 pages,
so that `memory.grow` answers as the native host's limits do. At most 256
inputs and messages wait for the game, and what comes past that is
dropped, as at the native host. The identity stays on the page: the worker hands up what the
game sends, the page signs it in the order it was sent and puts it on the
table; what arrives goes to the worker, which checks the seat, the
signature and the number (`seal.ts`) before the game sees it. Shapes are
read with the native limits (`shapes.ts`) and drawn on a 2D canvas. While
its panel is shown the page asks the worker for a frame each time the
screen is drawn, with the screen's clock: the game's time goes by that
clock, so every picture is as far on as the screen is, at any rate of the
screen. A page that is not shown stops asking, and the worker frames every
16 ms by itself, so that a table still comes to rest. Sounds
are made as the native host makes them (`sound.ts`), with Web Audio, and
at one window only the first seat's are heard. A game is told of keys
pressed and let go of (so that one can go by how long a key is held; the
panel lets go of every key when it loses the focus) and, once, of the
window's language, for a game with words of its own; a game leaves aside a
kind of input it does not know. Owners and admins switch tables in the
server settings, or on from the Games button where they are off.
`client/scripts/game.check.mjs` plays both games in Node, holds pool's
hashes to wasmi's and three seats and a watcher of Schrottdrift to one
arena; `e2e/smoke.mjs` plays three browsers at one table at each game and
`native/interop.mjs` the browser against the program.

### Cards and cases

Every member has a card that others see, with a picture behind its top.
Unless something else is there, the client makes that picture from the
member's identity key, and the server has nothing to do with it. Two
things can take its place, and a `member` (in `ready`, and in the frame
that says a member changed) says both: `card`, the hash of a picture they
uploaded, and `skin`, the item they wear. Where a member has both, the
client shows the uploaded picture; the server reports both and decides
nothing.

**A picture of one's own** (feature `card`) is the avatar a second time:
`set_card {data?}` carries base64 of a PNG, JPEG or GIF, or nothing to
remove it. The server reads the format and the claimed size without
decoding (`media.rs`) and takes a wide band: at most 256 kB (no more than
an avatar, so that the largest frame stays what it was), at most
1536 × 512 pixels, at least twice and at most four times as wide as high.
`limits` says so (`card`, `card_width`, `card_height`). It is stored beside
the avatars under its SHA-256, served at `/api/avatar/{card}`, deleted
when nobody uses it, paid for from the budget for the profile, and
announced with a `member` frame only when it changed. Whoever leaves
takes it along.

**Cases** (features `cases` and `cases_switch`). Members earn cases by
being in a voice channel, open them, and get an item; they may wear one
item on their card.

```
client → case_open                   no fields; the server rolls
client → case_wear {id?}             an item of one's own, or none
client → case_drop {id}              throws an item of one's own away
client → act {"k":"cases","on"?,"group"?}        the owner: on or off, and who earns
client → act {"k":"case_gift","user","n"}        the owner: n cases to a member
server → case_opened {item}          to the connection that asked, and to no other
server → cases {cases, add?, drop?, gained?, by?}
                                     to the member's devices, and to nobody else
```

- An item is `{id, tier, seed, heat}` and means nothing to the server:
  `tier` is a rank from 0, the commonest, to 4, `seed` 32 bits, `heat` 0
  to 1000 (per mille). What a tier is called and what an item looks like
  is the client's alone (`client/src/lib/skin.ts`); no name of a tier is
  in the database, in a frame or in the server. What everyone is told of
  a worn item is `skin {tier, seed, heat}`, without the id.
- **Who earns.** Whoever has the role `regular` or a higher one; a
  moderator gives and takes that role (see [Roles](#roles)). Before the
  role there was a group the owner named (`cases_group` in `ready`, meta
  `cases_group`): it is still set, sent and logged, and decides nothing.
  A group that is deleted takes the setting along. Separately the owner
  switches cases off and on: `features` lists `cases` while they are on
  and `cases_switch` always, so a client learns of the switch from the
  `server` frame, as with tables. Off, nothing is earned, opened or
  given; what people hold and wear stays, and they still choose what to
  wear and what to throw away. A new server has cases on.
- **Earning** is counted by the server and by nothing else (`cases.rs`,
  `App::cases_tick`): every 20 seconds it looks who is in which voice
  channel, and whoever counted at the last look and still does is
  credited the time between. Someone counts while cases are on and they
  have the role `regular` or a higher one, alone in the channel too. One
  constant (`NEEDS_COMPANY`, now off) would ask for at least one other
  member in the same voice channel. Muted, deafened, listening
  only: it counts. A member is in one voice channel however many
  connections they have, so more connections are not more time. Thirty
  minutes are a case, at most four on one UTC day (unix time divided by
  86 400 s); gifts do not count towards the four. At four for the day,
  or holding 200 cases, no time is counted and none is kept for later.
- **What is kept.** In the database, per member: unopened cases, the
  milliseconds counted towards the next, the day and how many it gave,
  the items and which is worn; and the two settings. In memory: who
  counted at the last look. So a restart, like going out and in between
  two looks, costs at most the time between two looks (40 s), and
  counted time is written at every look.
- **Opening** takes one case and stores the item in one transaction. The
  tier is drawn by the odds 60, 25, 10, 4, 1 of a hundred (rank 0 to 4),
  seed and heat evenly, all from the operating system's generator
  (`getrandom`), with the uneven end of the range thrown again. The
  request has no fields, and whatever else a client puts in it is not
  read. Without a case: `no_case`. Holding 640 items: `full`, and the
  case stays closed, until an item is thrown away. Every refusal of it
  names the request (`ref: "case_open"`), so that the one who asked can
  tell it from an error about something else. The connection that
  asked is sent `case_opened` with the item, which is its answer and
  changes nothing held; the `cases` frame after it, with the same item
  as `add`, is what puts it with the others, on that device as on the
  member's other ones.
- **Wearing** names an item of one's own or none; someone else's and
  one that is not there are refused in the same words. Everyone is told
  with a `member` frame when what is worn changed, and only then. An item
  thrown away while worn is worn no longer. Throwing away is told to the
  member's devices as `cases` with `drop`, the id.
- **Gifts.** The owner gives 1 to 10 cases a time to a member, as a
  signed action. What would pass 200 held is refused (`full`), not cut
  down. The receiver is told (`cases` with `gained` and `by: "gift"`);
  no other member is sent anything, and the action is in the audit log,
  which admins read.
- **What a member holds travels once.** `ready` carries
  `cases {n, today, ms, worn?, items}`: the unopened cases, the day's
  count, the time towards the next, the id of the item worn and every
  item, oldest first, at most 640. At 65 bytes an item at most that is
  about 42 kB, once per connection, against some 350 kB that a server
  takes as one frame from a client, 8 MB that it queues for a connection
  and 16 MB that the core takes as one frame (`MAX_FRAME_LEN`,
  `MAX_BACKLOG_BYTES`, `MAX_FRAME`).
- **Changes travel as changes.** After that, each change is one frame
  `cases {cases: {n, today, ms, worn?}, add?, drop?, gained?, by?}` to
  all of the member's connections and to nobody else: the counts and
  what is worn as they are now, never the items; `add`, the item that
  came out of a case; `drop`, the id of the one thrown away; `gained`
  with `by: "gift"` or `by: "time"` for cases that are new. It is a few
  hundred bytes whatever the member holds, and every device of theirs
  that applies the frames in order holds what a new `ready` would list.
  A frame is never left out for one connection: one that has more
  unread than the server queues is closed and reads `ready` again.
- **A client holds changes against what it has.** The web client
  (`cases.ts`, `applyCases`) and the core take a `cases` frame whole or
  not at all: an `add` that is no item or is held already, a `drop` of
  what is not held, the same id in both, a worn item that is not on the
  shelf afterwards, or an item more than the client's own bound (1024 in
  both, above the server's 640 and not moved by `limits`) leave what was
  held as it was. An honest server sends none of these.

Nothing new is signed apart from the two actions, which are signed as
every action is (`schatter-act-v1`), so `proto/` is unchanged. A picture,
what one wears and opening a case are a member's own matters like the
avatar and the name, which are not signed either; and an item is the
server's word from the start (it rolled it), so no signature of a member
could vouch for it.

### Desktop app download

The operator puts `Schatter-<n.n.n>.AppImage` and `Schatter-<n.n.n>-setup.exe`
into `{data_dir}/desktop/`. At start the server lists the highest version
(numeric compare; symlinks and directories are ignored) and hashes the files.
`/api/info` then carries `desktop: {version, linux?, windows?}` with
`{url, sha256, size}` per package, and `features` gains `desktop`. The info
object is shared, so the field also travels in the WebSocket handshake and
`server` frames. `GET
/desktop/{file}` streams a listed file as an attachment, without login; any
other name is a bare 404, so nothing outside the directory is ever opened.
A package is listed only if it did not change while it was hashed. The
route opens the file once, without following a link, and serves it only
if the open file is still the one the scan hashed (same size and
modification time, and on Unix the same device and inode); a file
replaced or written over since is a 404 too.
The native client's packages are listed the same way beside them
(`schatter-native-<n.n.n>-x86_64.AppImage`,
`schatter-native-<n.n.n>-windows-x86_64-setup.exe`, as its workflow names
them) under `native`, with the feature `native`; a pre-release is not
listed.

Trust: whoever runs a server can hand its visitors any program under that
name. In the browser a server can only touch its own page; the app holds the
user's identity key for every server. So the browser client offers the
download only from the server whose page it was loaded from, the app's notice
("Version x of the app is available from <host>") names the host of the
server that offers the version (never the name the server gives itself), and the app never downloads or installs by itself:
only when the user presses "Update" in that notice (or in the settings) does it load the
package, and it asks again before it restarts into it. What a server says about its package
reaches the main process through the page and is checked there once more: HTTPS only, the path
exactly `/desktop/<the name of this system's package of that version>`, a version above the
app's own (never back), a hash of 64 hex digits, a size of at most 1 GiB. No redirect is
followed; the download ends when the sender is silent for 30 seconds, after 30 minutes, or at
the first byte beyond the size it named, and a file whose size or SHA-256 differs is removed.
The hash is taken again right before the package is run. On Windows the installer then runs
without its windows and starts the app; on Linux the new AppImage is renamed over the running
one (same directory; it takes the new version's name if the old one still had its release
name) and started. A copy that cannot replace itself (not an AppImage, a directory it may not
write to, a server without HTTPS) shows the link to the download as before. The hash proves
the download arrived whole, not that the package is honest: it comes from the same server
(known gap 18).
The native client does the same with `native`: the link opens in the
browser. A `desktop` field
with a foreign or malformed `url`, or a version that is not `n.n.n`, is
ignored. The Windows installer is unsigned until there is a certificate.

### Desktop shell

`desktop/` is an Electron shell around the same client build. It serves the
files from `app://schatter/` (with the server's CSP) and runs the page with
`nodeIntegration` off, `contextIsolation` on and the sandbox on. The page's
only way out is `window.schatterDesktop`: `version`, `setVoiceState`,
`setUnread`, `setBackground`, `setKeys`, `setWords`, `notify`, `flash`, `onKey`, `onOpen`,
`gpuEncoding` and `setGpuEncoding`, the share's sound below, and for the app updating
itself `canUpdate`, `update`, `restartToUpdate`, `onUpdateProgress` (`desktop/preload.js`).
Main takes a message only from the main frame of its window at `app://schatter`, and
treats every argument as untrusted: states and keys are checked against fixed sets, text is
cut short, and only `app://schatter` gets the microphone, screen capture,
notification, full screen and clipboard-write permissions. The microphone
permission is never a camera: a request that names video is refused. Other links open
in the system browser. Details: `docs/design/desktop.md`.

The packaged app is built with Electron's fuses set (`build.electronFuses` in
`desktop/package.json`): it cannot run as Node (`runAsNode`), takes no
`NODE_OPTIONS` or `--inspect` (`enableNodeOptionsEnvironmentVariable`,
`enableNodeCliInspectArguments`), loads only from its asar
(`onlyLoadAppFromAsar`; `enableEmbeddedAsarIntegrityValidation` checks the
asar on Windows and macOS only), and gives `file://` no more than a browser
does (`grantFileProtocolExtraPrivileges`). No fuse covers Chromium's remote
debugging, so a packaged app started with `--remote-debugging-port` or
`--remote-debugging-pipe` ends at once. The switches the checks use
(`--auto`, `--probe-lock`, `SCHATTER_CLIENT`, and `SCHATTER_TONE` and
`SCHATTER_CSP`, read only inside `--auto`) count only in a development run.
`node desktop/check.mjs --packaged`, after `npx electron-builder --linux dir`,
checks all of this on the package; the release workflow does not run it.
Pictures and media come from any http(s) host, as in the browser: each one
tells its host the user's address.

The app spends most of a day in the tray, so what it holds there counts. When
the window has been out of sight for thirty seconds (hidden or minimised)
and the user is not in voice, main tells the preload script to trim, and
the preload script calls `webFrame.clearCache()`: the page's JavaScript is
collected, decoded pictures and other caches go, and the allocators hand
back the pages they kept for later. Chromium does this by itself only when
the whole machine runs short, so without it the page holds on to its busiest
moment: a call with a watched screen left 62 MB behind where it was measured.
Nothing the page shows or knows is lost. The message goes to the preload
script and not to the page, which can neither send it nor see it. It is not
sent during a call, where a collection is work beside the sound, and once
for each time away; a call that ends while the window is away starts the
wait again. `node desktop/memory.mjs` measures what each process holds
(PSS) in six states, from a start to a call that is over; the numbers, and
what was looked at and left alone, are in `docs/design/desktop.md`,
section 14. Most of what the app holds is Chromium's own and no switch
changes it: about 305 MB when started and idle, of which the page's
JavaScript is 5 MB. In the page, a row of the chat is what adds up (about
140 kB each, up to 2000 in a channel): it is laid out with flex because
Chromium keeps the track sizes of every grid, and the five grids of a row
came to 41 kB.

On Linux a screen share gets its sound from a virtual microphone the app makes with `pactl`
(`schatter_share`); the app links other programs' output into it with `pw-link` and leaves its
own out, so viewers do not hear themselves. The page asks for on or off (`shareAudio`) and may
name the programs to be heard, from the list the app gave it (`shareSources`, `sharePick`);
programs are told apart by the name they gave the sound system, so one that starts its sound
again is found again. On Windows the app hands over the sound of the whole system and Chromium
leaves the app's own out (`restrictOwnAudio`); sound by program there waits for Electron to
offer it (electron/electron#54628).

### Voice

Voice channels are rooms you are either in or not; there is no call to start.
The client opens one WebRTC connection per voice session: its Opus microphone
track up, one track down per other participant. Signalling rides the same
WebSocket (`voice_join` → `voice_answer`, then server-initiated
`voice_offer` / `voice_sdp` whenever participants come and go).

Before the microphone is sent it passes a voice gate in the client
(`client/public/gate-worklet.js`, on the audio thread). In the mode "When I
speak" the gate passes sound only while it hears a voice louder than the
threshold the user set. What is a voice is decided by RNNoise, a small neural
network compiled to WebAssembly and built into the server binary like the rest
of the client; the sound itself is not altered, only delayed by 30 ms. Where
WebAssembly is not to be had the gate goes by loudness alone and delays the
sound by 10 ms, and where the
browser has no AudioWorklet the microphone is sent as it is.

The server is a selective forwarding unit. It does not decode, mix or buffer
audio; each RTP packet is forwarded on arrival, so the server adds one network
hop of latency and almost no CPU. It is ICE-lite with host candidates on a
single UDP socket, which means no STUN/TURN infrastructure and exactly one
port to open. Behind NAT, set `--voice-ip` to the public address.

Loss concealment, jitter buffering, echo cancellation and noise suppression
happen in the clients (Opus in-band FEC and DTX are enabled).

The web client takes from a server only what a call can be: an offer or
answer is a string of at most 512 KiB (`frames.ts`, as the core), the screen slots of an
offer are short strings, and a remote voice or screen stream is kept only
for a member of that server, at most 64 of each. A microphone that goes away
mid-call is fetched again and the person told; a microphone or capture
fetched and not taken into the call is stopped.

A voice channel is written in as well (feature `voice_text`): it is a text
channel that can also be joined. Everything a text channel takes it takes
too, by the same checks and from the same budgets: messages with their
edits, deletions and reactions, ephemeral messages, files and the file
browser, what was read, mentions and the notification setting. Who may is
the channel's own lists (`send`, `react`, `attach`, `mention_everyone`,
`manage_messages`) next to `speak` and `share`; being in the call is not
asked, so someone can read along and answer without joining. Only a voice
channel can be joined (`voice_join` names no text channel), and deleting
one takes its messages and files along. The web client keeps the row of a
voice channel for joining and puts a button beside it that opens what is
written there and says what is unread; it shows neither on a server that
does not list the feature, and sends nothing about a voice channel's text
there. The native client does not show it yet (Known gaps).

Two things silence someone in a channel, and `voice_state` says which:
`listen_only`, when the channel does not let them speak, and `gagged`, when a
moderator muted them. They are told apart because a moderator can lift only
the second. Either way the server passes on nothing that person sends, a
screen included: `screen_start` is refused, and a share that is running ends.
A moderator's mute is kept in the database (`users.voice_muted`), like a
timeout: it outlasts leaving voice, a restart and leaving the server. A
member's own mute (`voice_state` with `muted`) is held to as well: their
microphone is not passed on, while a share of theirs still is.

Every track the server adds to a connection stays in its offers and
answers, stopped or not, so after about a hundred lines (`MAX_LINES` in
`server/src/voice.rs`, a voice 1, a picture 4, less a few per connection)
the server ends the connection with `renegotiate` and the client joins
again with none; the clients here do that by themselves, and the web
client starts a running share again and watches again what it watched.
Someone deafened is sent no sound, and so a voice that arrives while they
are deafened is given no line at all until they listen again; lines that
are there stay through deafening and listening again. That costs people
nothing (a deafened client hears nothing either way) and lets a program
that never listens, such as a bot that plays music or a film, stay in a
busy channel all evening: it joins deafened, and only its own share's
slots count towards starting over. Its share is not ended, and its
viewers not lost, by people coming and going (Known gaps 40 for someone
who listens).

Moving to another voice channel is a leave for those who see only the old
one; joining the same channel again as one was, or starting a running share
again, tells nobody. Leaving the server ends voice at once (`voice_closed` with
`left`). A `voice_sdp` that answers no offer the server is waiting on, and
a `screen_watch` of someone in the same channel who shares nothing, change
nothing and get no reply (rule 5); a client must not wait for one.

### Screen sharing

A screen share is two more tracks on the sharer's existing voice connection:
video (VP8 or H.264, the sharer's choice) and, where the browser can capture
it, the screen's audio in stereo. The server forwards them like voice, with
these differences:

- **Who may share.** Sharing takes the `share` permission of the channel
  and the `speak` one as well, and nobody silenced (timed out, muted by a
  moderator, in a channel where they may only listen) can start a share;
  a share ends when its owner is silenced.
- **Opt-in.** Video is only sent to participants who asked to watch
  (`screen_watch`). Server bandwidth is bitrate × viewers, not × channel size.
  A watch ends with the share: the next share of the same person starts with
  no viewers.
  Who watches is no secret: the sharer's `voice_state` lists them in `viewers`
  for everyone who sees the channel.
- **Keyframes.** When someone starts watching, the server asks the sharer's
  encoder for a keyframe so the picture appears at once; viewers' own
  keyframe requests are passed on too. A keyframe costs every viewer some
  sharpness, so each viewer's requests are rationed: one that follows soon
  after the last doubles the wait, from 2 up to 30 seconds. A viewer whose
  connection cannot carry the stream is in effect ignored rather than served
  at everyone's expense. A refused request is passed on all the same where
  nobody else watches, or where another viewer asked within two seconds:
  then the loss is on the sharer's side and all would wait. That happens at
  most once in two seconds.
- **Retransmission.** Lost video packets are resent on request; lost audio
  is not, because late audio is worthless.
- **Codec.** The server never transcodes, so a viewer must be able to decode
  what the sharer sends. When a viewer's connection has no place for it, the
  server tells the sharer what that viewer could show (`screen_codecs`,
  feature `codecs`), and the client starts the share again in the best codec
  all such viewers share. That lets a sharer try H.264 in its High or Main
  profile first, which not every browser decodes, and still end up with
  everyone seeing a picture. A share started again while it runs keeps
  who watches and comes to them on the tracks they already have, numbered
  on from the last packet sent: it costs them no new lines and no new
  offer, and is not announced again. Only the sharer's connection gets
  fresh slots for the new capture. Its timestamps are moved as well. A
  capture counts time from a start picked at random, a track is one run
  of time to whoever receives it, and a browser throws a picture in a new
  codec away as left over when it is stamped earlier than the last one it
  had: at every other change of codec the picture of those already
  watching stood still, until they watched anew. So on each viewer's track
  the first packet of the new capture goes out as long after the last one
  sent as it came after it, and the rest keep their distance to that.

Negotiation stays server-driven: `screen_start` makes the server offer empty
slots, which the client fills with its capture. Which codec is sent follows
the order of the codecs in that offer, so the client puts its choice first
before it applies the offer; what its answer lists does not decide it.

The person sharing says what it is. *Text and code* stays sharp and gives up
frames when the connection is tight; *games and video* stay smooth (60 fps
unless changed) and give up sharpness, with half as much bitrate again.
Sharpness is given up to a floor only (`client/src/lib/floor.ts`): a browser
left to itself shrinks such a share down to 320 × 180, so one that sends less
than 0.6 of its height for two readings is held at two thirds of its width
and height and 30 fps at most, and gives up frames from then on. It is let go
once the connection has carried half the share's bitrate ceiling for ten
seconds, 30 seconds after it was held at the earliest, and twice as long each
time it fell again, up to four minutes. A browser that does not say what its
connection carries has its share let go when that time is over, to see
whether it stays up. The
bitrate ceiling follows from resolution and frame rate, or is one of a few
coarse steps; either way it stays below what the server passes on
(`limits.screen_mbit`). The sharer's browser adapts its bitrate to its own
uplink. A viewer on a weak downlink gets the same stream as everyone else:
the remedy today is a lower step for all; simulcast layers are **planned**.

Why through the server rather than peer-to-peer: the sharer uploads once
regardless of audience, nobody's IP address is exposed to other members, and
it works through the one UDP port that is already open. The price is server
bandwidth and that the server could see the stream until end-to-end
encryption exists. A direct mode for small audiences is **planned**.

## The Rust core

`core/` is what a client needs below its interface, for a desktop app, a
bot or a command line: no window, no microphone, no codec.

- **Identity.** The key, made on the device, and the file the web client
  exports and imports, so one identity serves both. The copies of the
  secret made on the way in and out are overwritten when done, as far as
  that can be done; what `Identity::secret_hex` and `Identity::export`
  return is the caller's to wipe.
- **Session.** One connection to one server. It makes the server prove its
  key over a number the server could not know, refuses a server whose key
  is not the one that was at this address before (the caller keeps the id
  between visits), signs the login for this server at this address, signs
  what is sent, and checks every signature that comes back: a message or
  an entry of the audit log says whether its author signed it, a reaction
  nobody signed is dropped, a deletion says whether whoever is named
  deleted. The server's nonce is 64 lowercase hex digits, as a server
  makes it, or the handshake ends. A `server` frame that names another id
  is reported as forged, as a `ready` that does is. An edit does not name
  its author; whoever keeps the messages checks it with the same functions
  (`State` does). The list of who reacted to a message (`reactions`) does
  not name its channel: the session remembers the channel of the last
  4096 messages it passed on verified and checks each entry against it,
  leaving out whoever did not sign; the list for a message it has not
  seen is dropped as unreadable.
- **Voice.** The WebRTC connection (str0m, the library the server uses),
  as a state machine without a socket, and a task that runs it on one:
  microphone up, voices and watched screens down, as encoded frames.
  Only Opus, VP8 and H.264 are taken. A voice and a screen's sound are
  stamped straight after the frame before (`send_voice`,
  `send_screen_audio`) or at a time the sender names (`send_voice_at`,
  `send_screen_audio_at`), never back in time: a sender that pauses and
  sends nothing meanwhile says so, and a browser plays the pause as a
  pause instead of stretching the sound to catch up with frames it takes
  for late (measured in `docs/design/bots-media-spike.md` §5). A STUN request from an address the
  server did not name as a candidate is dropped before the engine sees
  it: the server is ICE-lite and asks nothing, and such a request would
  leave the engine another candidate for good.

It holds the server to what the server holds clients to:

1. **Nothing a server sends ends the program.** Not a frame, not a session
   description, not a datagram. A frame that cannot be read is dropped and
   reported; a server that sends nothing else is left. Should the voice
   engine fail on what it is fed, that ends the call, which can be joined
   again, and nothing else.
2. **Everything has an end.** A frame is at most 16 MB. A session
   description is at most 512 kB with 16 candidates; a connection takes
   512 m-lines (live or not, of someone or of nobody), 64 remote
   addresses, and 64 offers at once with one more every 250 ms; past any
   of these the call ends. The queues between the core and its user are
   bounded in events (256) and in bytes: while 16 MB of frames wait to be
   taken, nothing more is read, requests and pings still go out, and the
   server's silence is not counted. Media that finds a queue full is
   dropped. Whatever is kept by the thousand has a size it may have
   (`wire::MAX_ID_BYTES` and its kin, several times what a server sends:
   an id 64 bytes, a name 512, a topic 4 kB, a text 128 kB, `meta` 64 kB, a
   list 256 entries), and a message at most 64 kinds of reaction, however
   they come. A member, channel, voice state, message or edit larger than
   that is left out, one by one; the rest of its frame is read. Only a
   server that describes itself larger than any server does (in
   `challenge`, `ready` or `server`) is not read at all, since a client
   keeps that description. What a server says in an error is quoted in a
   few hundred bytes (its code in 64, its message in 300), and what it
   refers to only if that is an id or a word of at most 64 letters,
   digits, `_` and `-`.
3. **Nothing waits for ever.** Connecting, each step of the handshake and
   every write have a time; a server that says nothing for 70 seconds (it
   pings every 25) is left. Leaving a call takes at most six seconds,
   whatever the call's task is waiting for: should it not end within
   three, it is stopped and the server is told from here.
4. **What would break a signature is not sent, and not believed.** A line
   break in a field that is signed as one line is refused here before it
   is signed. Before a signature that comes back counts, each field of the
   signed string is held to the form a server holds a sender to (`verify`):
   an id is an id (`proto::valid_id`), a channel 1 to 64 bytes on one
   line, `meta` and every other field before the last on one line, a time
   between 0 and `proto::MAX_TIME_MS`. What is not counts as unsigned, so
   a text cut along other lines is not its author's. At most 1000
   signatures are checked for one frame (an honest page holds 100):
   messages beyond that are passed on unverified, audit entries as
   unsigned, and reactions are left out. A conversation under an id that
   is not its own is not passed on. An ephemeral message is passed on once
   by a session (by author and id, 4096 at a time at most); across
   sessions a program remembers with `ephemeral::Seen`, as the native
   client does.
5. **Each of these is tested by breaking it**: against a server that lies,
   stalls, floods and forges (`core/tests/hostile.rs`), with 150 000
   damaged frames, each read one taken into a `State` that must stay
   within its bounds, 100 000 more put through every check of a signature,
   and 1500 damaged session descriptions, all from a fixed seed
   (`core/tests/damaged.rs`), and against the real server for every request
   and every answer there is (`core/tests/session.rs`, `voice.rs`).

- **State.** What a client knows about a server, built from `ready` and
  kept up by applying frames: members, channels, who is in voice, and a
  log of at most 2000 messages per channel, each with at most 64 kinds of
  reaction, whether they came one by one or with the message (`me` on
  those is the server's word). Since anyone can hand it frames, it holds
  what it keeps to sizes of its own (`wire::MAX_ID` and its kin, smaller
  than the session's for a text, 64 kB, and a topic, 1 kB: what is larger
  is passed on and not kept), and to budgets in bytes: a log 32 MB,
  all logs 256 MB, members 128 MB, voice 64 MB. Past a log's budget its
  oldest messages go (its newest while it is read backwards), past that
  of all logs the oldest of the largest other log; a member or voice state
  past its budget is not taken in. A channel or conversation that a
  `ready` lists twice is taken once. The log is a window that moves: a
  page from further back lets the newest go, and the log says that newer
  messages are missing (a message that arrives meanwhile is not put in
  after the gap); a page forward lets the oldest go. An edit is checked
  here, against the author of the message it edits, and an `edited` no
  later than the edit a verified message holds is not taken; a page of
  history that brings the message again replaces it, older or not. Every
  `deleted` and `purged` is applied, signed or not, since a server can
  withhold a message anyway; the log remembers its last 64 removals and
  whether each was signed (`Log::removed`), which no client shows yet.
- **HTTP.** What travels beside the WebSocket (pictures of members, files,
  thumbnails, sounds, the pieces of an upload) goes over a plain HTTP/1.1
  client of its own: one request per connection, no redirects, a head of
  at most 16 kB, a body of at most what the caller allows, all of it
  within the time the caller gives. A body framed two ways (two
  `Transfer-Encoding` lines, or one with `Content-Length`) is refused, and
  at most four interim answers are passed over before the answer. A file
  too large for one answer is asked for in pieces (`http::get_range`, a
  `Range` of bytes): a piece is taken only when its `Content-Range` names
  exactly the bytes asked for and the body is that long (shorter only
  where it ends the file), and a whole file only for a piece from 0 that
  it fits in; the film bot fetches a film so (`bots/media`, `files.rs`).
- **Tables.** The session keeps the tables it asked to sit at (16 at
  most) and who the server last said sits there. A frame about any other
  table is dropped; data from someone the server did not seat is reported
  as forged; data that does not decode to 1 to 4096 bytes, and a table of
  more than 16 people, of something that is no key or of someone twice,
  as unreadable. What is passed on is decoded.

- **Ephemeral messages.** Sent and signed (`Handle::ephemeral`), checked
  as they come (signature and time) and passed on once by a session,
  their files read and put together (`ephemeral::files`,
  `ephemeral::Incoming`); until when one is shown (`ephemeral::until`)
  and which were taken already, across sessions (`ephemeral::Seen`), are
  there for the program; see
  [Ephemeral messages](#ephemeral-messages).

- **Panels.** What a bot shows beyond text, typed (`panel::Panel`) and
  given only for a message whose signature held and whose author is marked
  a bot now (`State::panel`); see [Panels](#panels).

- **Presses.** Sent signed (`Handle::press`); passed on to a bot only with
  the presser's signature over what they name, of now and once a session
  (`press::fresh`, `press::Seen`), and asked of what the bot knows
  (`State::press`, `press::target`); see [Presses](#presses).
- **Commands.** A bot declares its list with `Handle::set_commands`
  (signed, refused here if the server would refuse it) and types a run
  with `command::Run::of`, against its own list; a client asks with
  `Handle::bot_commands`, gets `Frame::BotCommands` with only the lists
  each bot signed and that read as they must, each bot once and at most
  64, runs one with `Handle::run`, and asks `State::command` which
  messages to draw as one; see [Commands](#commands).

- **Cards and cases.** Read, held to what they can be, and passed on;
  the requests and the two actions are there to be sent. A member's
  `card` that is no hash and a `skin` outside its ranges (tier 0 to 4,
  heat 0 to 1000) are taken out, in `ready` and in `member`, and the
  member is passed on without them. The `cases` of a `ready` are passed
  on whole or not at all: more than 1024 items (`wire::MAX_ITEMS`, the
  core's own bound whatever `limits` says), an entry that is no item, an
  id twice or a worn item that is not among them, and the member is told
  of no cases. The session keeps the ids of what that `ready` listed (at
  most 1024 short strings) and holds every `cases` frame against them:
  an `add` that is no item or is held already, a `drop` of what is not
  held, an item more than 1024, a worn item that is not held afterwards,
  more new cases than cases or a source that is neither `time` nor
  `gift` make the frame unreadable and change nothing; a frame that
  passes is taken into the ids. So what is passed on always adds up to a
  shelf that can be, and a server that adds items for ever adds none
  past the bound. A list of items inside such a frame is not read.
  `case_opened` with an item that cannot be is unreadable; it changes
  nothing held. See [Cards and cases](#cards-and-cases).

Not in it: reconnecting, checking a file against its signed hash, and
everything that makes or plays media.
Those are the program's around it (see [The native client](#the-native-client)). A core that trusts the server's key in place of its
certificate needs the login bound to the TLS connection first; until then
it checks certificates as a browser does (see Known gaps), against the
usual authorities and whatever roots the caller adds, and speaks TLS 1.3
only, as every Schatter server does.

## The native client

`native/` is Schatter as a desktop program without a browser inside: a
window on the core, drawn with Rune (github.com/anomalyco/rune, held to
one commit), in the web client's design and with its features. It is a
workspace of its own, because the window needs system libraries and exact
versions the server does not (`native/README.md`). It runs on Linux
(X11 and Wayland) and is built for Windows.

```
  ui.rs, ui/  the window; a State per server, drawn       (the window's thread)
     ▲ Update            │ Cmd
     │                   ▼
  net.rs      Sessions, the Call, files, reconnecting      ("net": tokio, one thread)
     │  Opus frames ▲        │ H.264 frames ▲      │ HTTP
     ▼              │        ▼              │      ▼
  audio: Mixer → sound card  "decode" → stage → window   fetch: pictures, files, uploads
         sound card → gate → Opus   "share": capture → H.264 (+ "share-sound" on Linux)
  desktop.rs: "notify", "notify-clicks", tray, "keys"

  play.rs    a game's panel: input in, newest picture out    (the window's thread)
     │ Input, sealed messages  ▲ shapes, events (sounds: to net.rs, played as the tones)
     ▼                         │
  game thread: wasmi, the module in its box, signing and checking
     │ Link: a loopback at one window; over the server, table_send
     ▼ out, table_data in (started by net.rs, which holds the identity)
```

- **The web client's design and words.** The themes are the web client's
  tokens (`client/src/theme/themes.css`), the icons its own
  (`Icon.svelte`), the words its locale files and the emoji its list, all
  read when the program is built (`build.rs`). Only what the web client
  has no words for is in `native/locales`. The same server state gives the
  same screen.
- **Three themes of its own**, Glass, Clear glass and Liquid metal, which
  set what surfaces are made of as well as their colours
  (`ui/material.rs`), and still no size or place. Glass is Rune's own
  drawing and stands still: lights under the window, panes that let them
  through, floats that blur what is under them; where the system asks for
  less transparency, both kinds of glass are their colours alone. Clear
  glass has lenses where things float, and Liquid metal its metal: both
  are drawn by `effects.rs`, which Rune hands every frame: Rune's own
  frame, and a layer of `rune-fx` (the same repository, the same commit)
  in each place the window marks. Without a marked place, in every other
  theme, the frame is Rune's and the window rests as before. A lens stands
  still and asks for no frame. With metal the window draws on while it
  flows, which it does only while the window is in front and the system
  does not ask for less motion.
- **Clear glass shows what is behind the window.** A window has to be
  made for it, so only a program started with that theme has such a
  window (`main.rs`); every other start makes the window it always made.
  Where the desktop says it can blur what is behind (Windows 11's acrylic,
  a Wayland desktop with a blur protocol), it is asked to; where it does
  not say so it is not asked, since Rune makes a window solid whose
  desktop was asked and could not, and what is behind then shows as it
  is, under more smoke (any other Wayland desktop, X11 with a compositor).
  Whether the surface lets anything through, and whether the blur came,
  is read from Rune at every frame, never assumed; where neither holds,
  the theme keeps its own lights.
- **One thread owns the connections.** The window sends it commands and is
  sent frames and statuses; it never waits for the network. Each server
  has a connection of its own, a task that reads it, and a number that
  goes up when it is made again, so that what an old connection still
  says is not taken for the new one's. A lost one is tried again after 1,
  2, 4 … 30 seconds with a little chance in it, to the same server key or
  not at all; the wait starts over from a second only after a connection
  that lasted 30 seconds (or when the person connects), so a server that
  lets one in and closes at once is tried ever more slowly. What the
  window sends to a server (messages, edits, reactions, pokes, requests,
  the pieces of an ephemeral transfer) goes on a task of its own, at most
  64 waiting for each server, past which it fails at once: one that stops
  reading holds up only what goes to it. Joining and leaving a call or a
  table, what the call is told (mute, screen, watching), a game's moves
  and an ephemeral message itself are still awaited on this thread. Media
  never crosses the window's thread, except the newest picture of a
  watched screen, which the window takes when it draws.
- **Sound.** The microphone is opened when a call is joined (or the
  microphone is tested) and closed when it is left. It is encoded where it
  is captured and dropped there when the connection cannot take it: late
  sound is worth nothing. A sound of the soundboard is mixed into what is
  captured. Each voice that arrives is decoded into a queue of its own (at
  most 200 ms; playing starts at 60), no faster than 1.5 times the length
  its packets say they hold and half a second ahead at most: what comes
  faster is dropped before it is decoded. Each has a gain per person and
  per screen, the person's volume (1 without one), forgotten when its
  track goes; the sound card's thread mixes them and this side's own
  sound (tones, the soundboard, hearing oneself: at most 10 s). Without a
  sound card the call works all the same, and the window says what is
  missing.
- **Echo cancellation.** While it is on, the mixer keeps a mono copy of
  what it played, at most 300 ms, and the capture thread hands it and each
  10 ms of the microphone to WebRTC's AEC3 (the `aec3` crate), which finds
  the delay between them and takes the one out of the other, before the
  voice gate. Only the canceller runs (its own high-pass, noise
  suppression and gain are the gate's). Its graph cannot move between
  threads, so it is made on the capture thread and let go of there before
  that thread ends. Should it fail or panic, the microphone goes on as
  captured for the rest of the call.
- **The voice gate** (`native/crates/gate`) sits between capture and the
  encoder, on the capture thread: a high-pass at 100 Hz, then RNNoise
  (nnnoiseless, its weights compiled in) on every 10 ms, which says how
  likely the sound is a voice and takes noise out of it, at most 20 dB of
  it. The gate opens only on a tick that RNNoise takes for a voice, that
  stands out of the noise floor of four speech bands (the lowest each was
  in the last 1.6 s), that RNNoise keeps most of when it takes out noise,
  and that is louder than the floor the sensitivity sets; it stays open
  after the voice for as long as the person chose (100 ms to 1.5 s, 300 ms
  unless they did), and a steady sound starting out of quiet opens it
  on trial for 150 ms (the hiss before a vowel). The sound is delayed 30 ms
  so that the gate is open before a word arrives. While it is closed nothing
  is encoded or sent. A level control raises a quiet voice by up to 20 dB,
  6 dB a second, only while it is surely a voice (it can be switched off,
  as the web client's "automatic microphone level"), and a limiter keeps
  peaks at -1 dBFS. A gap of more than 200 ms in capture (muting) makes it forget
  the sound it held. Whatever comes in — numbers that are not numbers,
  values out of range, frames of the wrong length — is made silence or
  refused; after the first frame nothing is allocated or locked. It costs
  about 0.2 ms a frame of 20 ms on one core (release build); the echo
  canceller about 0.3 ms more.
- **Screens.** Video is H.264 only, both ways, with OpenH264: the client
  says so when it joins, and the server tells whoever shares in another
  codec to change (`screen_codecs`). Up to four screens are watched at
  once; each has a decoder thread of its own, counted for as long as it
  runs and gone with its track, so that screens which come and go start
  no more of them (what was still queued for a track that ended is
  dropped, not decoded); frames it cannot keep up
  with are dropped before it, and a frame that does not decode asks the
  sharer for a whole picture, once a second at most. Before OpenH264 sees
  a frame, its NAL units are checked and a stream that announces a picture
  larger than 4096 × 4096 is refused. Colours are read the way the stream
  says (a browser sends a screen in full range and BT.709; read otherwise,
  everything is darker). Each watched screen is one picture (`stage.rs`)
  that a decoder sets anew and Rune draws again by itself; the window is
  woken only when a screen comes, goes or changes its size. Sharing captures the screen, a monitor or
  a window (X11, or GDI on Windows; under Wayland what the desktop's
  portal hands over through PipeWire), at the size, rate and bit rate the
  settings give, the web client's table; a viewer's request makes the next
  picture a whole one. A stream the desktop ends (its own "stop sharing",
  a closed window) ends the share; its last picture is not sent on. On
  Linux the screen's sound comes from a sink of its
  own that every other program is linked into (`pactl`, `pw-link`,
  `parec`, and `pw-dump`, of which at most 64 MB is read), on Windows from WASAPI's loopback of the output device, as the
  desktop app does on each, made 48 kHz stereo and sent as stereo Opus.
- **Messages** (`ui/markup.rs`) are read as the web client reads them. A
  message is parsed once for its id and text, not on every rebuild, and
  the parse is linear in the text; at most 100 formatted pieces a
  message, the rest plain text. An address ends at whitespace, at one of
  `` <>"'` `` or at a direction control, and only a host a URL parser
  takes makes it a link. A link is drawn isolated, left to right; a host
  of other than ASCII is shown in Punycode; it opens with what a browser
  would write as `%xx` written so. A long message, ephemeral or not, is
  cut until it is opened. A mention goes to whom was picked in the list
  of members; a name typed and not picked stays text.
- **A bot's panel** (`ui/panel.rs`) is the core's `State::panel`, drawn
  under the text as plain text in a few elements and part of what tells
  a row changed, so an edit or the mark going redraws it; none on a
  message folded away. It starts no thread, queue or picture. Pressing
  (`press` listed, someone else's message) goes through the core's
  `press`: one waiting press a panel and 16 a server (`ui/panel.rs`
  `Presses`), each ended by the bot's edit or next message there, by
  `press_sent` with 0 or an error at once, or after 15 s by the window's
  clock of a second; 64 ends kept, and an answer for no press dropped.
  A progress counts on by that same clock, which draws again only while a
  bar shown moves (`Progress::moving`), held to its `at` and `of`. What is
  kept at the top of a channel (`kept`) is asked for when the channel is
  opened and after each `ready`, drawn from `State::kept` (at most 3)
  above the list, pressable, folded per channel in `settings.json` (at
  most 200 channels); keep and let go are offered in a message's toolbar
  to whoever may manage messages there.
- **A bot's commands** (`ui/command.rs`, feature `commands`): `/` at the
  start of an empty line opens the palette, whose lists are asked for each
  time it opens, never pushed; only the answer for the place last asked
  about is kept, at most 16 bots marked a bot now, each once. A chosen
  command takes the line's place as fields (a member or channel completes
  as a mention does, a needed choice starts on "Choose" and steps with the
  arrows); Enter sends it as a message whose `meta` is the run alone, and
  what is wrong is said on the line's notice. A run in a channel is one
  quiet line from `State::command`, checked against the bot's list where
  it is known, its options named by label; nothing a bot or server sends
  opens or changes the line.
- **Pokes** are shown and sent as in the web client, only where the
  server lists them: 4 shown for a server, none from someone blocked, and
  one id rung for once while the program runs (of the last 200 that
  came).
- **Pictures and files** (`fetch.rs`, over the core's HTTP). At most four
  requests for pictures run and 256 wait, of which one server has at most
  two running and 64 waiting, so a slow server holds up only its own;
  what finds its queue full is not fetched now and is asked for again
  when it is drawn next. A file named in a message is checked against the
  SHA-256 its author signed before it is shown or saved. A picture is
  decoded off the window's thread, no larger than 8192 pixels a side and
  256 MB each while decoding (with four at once, about 1.3 GB at worst),
  and made no larger than it is drawn (a thumbnail 800 pixels a side, a
  face 160); only PNG, JPEG, GIF and WebP reach a decoder, whatever else
  the library could read. The window keeps 400 at most, the one drawn
  longest ago going first, and 256 MB of them: past that, whole pictures
  go first and are fetched again when opened, then the oldest
  thumbnails, which stay blank until the pictures kept take half of that
  again; avatars are not let go for room. A picture that did not come is
  asked for again after a minute, and the viewer says it could not be
  read rather than that it is loading. A file's name is shown as it
  would be saved, with nothing in it that turns its ending around. A
  download is read up to the size its message names (2 GB at most), two
  at a time and 16 in all, held in memory until it is checked against
  its hash, then written beside its place and renamed into it.
  Uploads go two at a time and 64 at most, in pieces against a ticket
  the server hands out within 15 seconds; a ticket is taken once for each
  part, only from the server the upload goes to and only for its own
  path there, whatever host it names. An upload resumes where the server
  says it stopped, with at most every piece twice and 8 more sends; a
  photo loses where it was taken (JPEG APP1/APP13 but its orientation,
  PNG text) if the setting says so.
- **Sounds of the soundboard** (`sounds.rs`) are anyone's files: at most
  5 MB read and 30 s kept, decoded (symphonia; Opus by libopus) to mono at
  48 kHz inside a guard that turns a decoder's panic into "not a sound".
  A panic is all it catches: an allocation that fails aborts. So what a
  file says a decoder allocates by is checked first (at most 2^18 frames
  a packet), and a file is read for at most 2^18 packets and 2^26
  decoded samples. The 16 played last are kept decoded.
- **The desktop** (`desktop.rs`). Notifications go over D-Bus from a
  thread of their own, at most 4 waiting; another thread listens for a
  click and knows the last 32. A tray (StatusNotifierItem) and keys that
  work in other programs (global-hotkey, on a thread of its own) ask the
  window for things through one channel; only the person and the local
  desktop write to it, never a server.
- **The screen is the person's.** Slots for a screen share that the server
  offers without having been asked are handed back, and nothing is
  captured. One share runs at a time, and one the server ends is started
  again only by the person. A target that was chosen and is not there any
  more (a window closed or from an earlier run, a monitor unplugged)
  fails the share: the whole screen is never shown in its place, and
  Share or Ctrl+Shift+S ask to choose again. A window is the choice for
  the running program only, not kept. On X11 and Windows a window is read
  from the screen where it stands, so what lies over it is shared too;
  the share menu says so. Under Wayland the desktop's portal shares the
  window itself, and its dialog, once open, cannot be cancelled from
  here; it is opened once for each time the person asks.
- **Games** (`native/crates/game`, `docs/design/games-proposal.md`). A game
  is a WebAssembly module run by wasmi on a thread of its own, one game at a
  time. The window hands it input through a queue of 256 (dropped when
  full) and takes the newest list of shapes when it draws, looking every
  16 ms while a game is open; it never waits for the game. With every look
  it asks for a frame, and the game's next picture is drawn then, for that
  moment: one clock for the table and the window, so that a moving ball
  is not shown twice in one place and jumps the next time. When the
  window has not asked for 100 ms the thread frames at its own pace, every
  16 ms. A game answers a frame with what it wants: another frame, or
  another at once because it simulated less than its clock asked (pool
  does 40 ms of table a call); then it is called again, at most 8 times in
  one go, each call with its own fuel. A module gets
  six imports (draw, send, log, finish, random, sound) and nothing else; no
  floats, no start function, no second memory, no SIMD or threads. Its ends:
  2 MB of module, 16 MB of memory, 20 million units of fuel per call (out
  of fuel once stops the game; what that is in time depends on the code
  and the machine: some 8 ms of pool's code and 25 ms of a tight loop, in
  the release build where it was measured), the imports paid for in it
  (1 000 a call, 4 a byte they read, write or draw, 5 000 more for
  `random`, so that no loop of imports outlasts one of instructions),
  10 000 shapes and 1 MB of
  shapes a frame, messages of at most 4096 bytes, 10 at once and 10 a
  second, log lines of 256 bytes, 5 a second, sounds 16 at once and 60 a
  second, frames at least 4 ms apart. Input is the pointer (moved, pressed,
  let go of), a key pressed and a key let go of, the wheel, and once the
  window's language. A game does not send sound: it names one of
  the host's few sounds (a ball on a ball, a cushion, a pocket, a cue, and
  Schrottdrift's cascade, fuse chime, heavy blast, drone motor and flyover;
  made on this machine, from tones and noise) and how loud; at one window, where
  both seats' games compute the same table, one is heard. They are played
  as the tones are, on this machine only and never sent: into the call's
  mixer while there is a call (so that the echo canceller takes them out
  of the microphone), else on the sound card opened for playback alone;
  silent while deafened, or switched off (Ctrl+Shift+K). Whatever
  the module returns is checked before it is used: a pointer and a length
  outside its memory, a list of shapes that does not read, more than its
  share, a trap or a loop stops the game with a line saying why; the
  window, the connections and the call go on. A game that is closed ends
  at its next import and is called no more: its thread ends within a
  call, whatever was still queued for it. What a game sends is
  numbered and signed by the host (`schatter-game-v1`,
  `proto::game_payload`), never by the game, with the player's identity at
  a table, or with identities made for the game when its players sit at
  one window; what arrives is checked (a seat, its signature, the next
  number) before the game sees it, and a gap in the numbers stops the game.
  Messages reach the table through one trait, `Link`: a loopback for the
  players at one window (Ctrl+Shift+P), or a server's relay
  ([Tables](#tables)). The games are `play::GAMES` (pool, Schrottdrift),
  their modules compiled in. A game at a table (one, on one server, at a
  time) is started by `net`, which holds the identity: when as many sit at
  the table as the invitation said play, it starts the game thread with
  the first of them the server named as the seats and the
  person's identity for their own seat, hands `table_data` straight to the
  game's queue (never through the window), and sends what the game sealed
  with `table_send`. An invitation is a message carrying `meta.game`; only
  one its author signed is offered, only in the channel of its table, and
  every field is held to what it can be. Where a server has tables off, the window says so instead of
  offering a game there, and a game under way there ends saying why. A
  lost connection ends a game at a table on that server: what was missed
  meanwhile cannot be caught up yet.
- **Coming back.** The voice channel is joined again with the connection.
  A voice connection that worked and then broke, or that the server starts
  over (`renegotiate`), is made again, at most five times in a row with
  growing waits. One that the server refused (an `error` that refers to
  `voice_join`), closed on purpose (`moved`, `kicked`, `timed_out`,
  `no_access`, `channel_deleted`, said in the web client's words) or that
  never came up is not: that is someone's decision, or would fail the same
  way.
- **What is kept.** `identity.json` (the web client's format, readable by
  its owner only on Unix; on Windows the profile's own permissions);
  `server.json`: the servers in the rail (32 at most) and the key of
  every server that was reached (64 at most, each name cut to 64
  characters), under one spelling of its address, changed under one lock
  and never written larger than it can be read back (256 kB) — if that
  file cannot be read, no server is taken on trust and the person is told
  why; one torn by two writers or written too large by an older version
  is mended with its keys; `settings.json`, held to its ranges when read;
  `voice.json`; one's own sounds and picture. Every file is written
  through a temporary file of that write's own and renamed into place,
  and a server reached again with nothing changed is not written.

It holds to the rules of the core, with these ends of its own:

- **Threads:** the window's; `net` (tokio on that one thread); a `decode`
  thread per watched screen (4 at most, counted until they have ended,
  also after their track did); `share` while sharing, with `share-links`
  and `share-sound` on Linux, `share-sound` on Windows, and `portal` and
  `pipewire` under Wayland; while the sound card is open (a call, a test
  of the microphone, a tone or a game's sound),
  `schatter-audio-drain`, `schatter-audio-capture` when the microphone is
  taken, and `schatter-audio-card`, which holds the card's streams, with
  the system's sound library's own threads under it (one card thread at
  a time: while one does not answer, no other is started and the window
  says why); `schatter-audio-names` now and then for the list of devices,
  one at a time (and `schatter-audio-tone` in place of the card under
  `SCHATTER_AUDIO=tone`, for tests); `notify`, `notify-clicks` and
  `keys`, and the tray's (ksni); `updates` and `asks`, which hand the
  window what the connection and the desktop say; `game` while a game is
  open; and tokio's blocking pool, for decoding pictures and sounds,
  opening and closing the sound card, reading, hashing and making the
  thumbnail of a file to upload, and reading and writing the files the
  person sends ephemerally, saves or plays from their own sounds.
- **Queues:** 1024 updates between the connection and the window (when
  they are not taken, frames wait and the core stops reading: a flood stays
  at the server's end; levels are dropped first), of which up to 64 at
  a time are handed to the window and the next only once those were taken
  in; past those, 256 updates of the network thread's own while the
  window takes nothing, in which levels go at once and the oldest notices
  go first, while statuses, upload results and pictures are kept, 1024
  at most; 64 sends waiting for each server; 16 frames from the media
  threads, 64 from the network tasks; 8 frames before each decoder; 4
  notifications; 4 pokes shown for a server (8 drawn in all), the ids of
  200 that came and of 16 on their way, and a tone or notification for one
  every two seconds at most; requests for pictures as above, and one
  answer for each picture fetched, on a channel of no end of its own that
  the fetcher's 256 bound; 2 downloads running and 16 in all; 256 inputs and
  messages into the game thread and 64 events out of it (dropped when full;
  the line that says a game finished, and the one that says it stopped, are
  kept aside and never dropped), 64 sealed messages between the game thread
  and the connection (dropped when full). Commands from
  the window and asks from the desktop are not bounded, and only the
  person makes them.
- **Pictures and media:** 8 screens on the stage, 400 pictures and 256 MB
  of them in the window, 48 layers of metal and lenses in a frame, 64 voices in the mixer, 10 s of sound of its own and 16 of a
  game's sounds playing at once, 300 ms of
  what was played for the echo canceller, 1 s of a screen's sound waiting
  to be framed on Windows.
- The voice gate holds 30 ms of sound and a fixed state of a few kilobytes
  per call, starts no thread, and reads nothing from the server.
- **Ephemeral messages:** 32 transfers and 64 MB of files on their way in,
  128 MB of whole files and 200 messages a server in the window; a file
  that does not fit is said not to have arrived.
- **Games:** one at a time, at one table on one server at most.

## Roles

`owner` > `admin` > `mod` > `regular` > `member`, and one rule for all of
them: whoever acts on a person by their role acts only on someone below
them.

- A **member** is whoever joined: a guest, as the web client lists them,
  folded away at the end of its member list.
- A **regular** ("Mitglied") is a member someone vouched for. The role
  gives no authority; it is what earns cases (see
  [Cards and cases](#cards-and-cases)). The feature `regular` says that a
  server has it. A client that reads roles strictly has to read one it
  does not know as the lowest: the Rust core from before this role could
  not read a `ready` that named it.

- A **moderator** makes members regulars and regulars members again,
  times people out, kicks and bans them, lifts bans, mutes and
  disconnects them in voice channels the moderator can see, lists and revokes invites, looks
  up when someone joined and through whose invite (`member_info`), and reads the
  audit log as far as it is about people or about channels the moderator can
  see. A ban is lifted or replaced (to shorten it, say) only by someone at
  or above the rank of who made it: moderators share their bans, an admin
  or the owner lifts a moderator's, and one made by someone who is no
  longer a member any moderator may lift. By default moderators also delete other people's messages, sort and
  delete the files of a channel, and ping everyone in it.
- An **admin** also makes, changes and deletes channels and groups, sets who
  may do what in a channel, makes members moderators, looks after the
  server's sounds, and switches tables (games) on and off. Admins see every channel, and no direct message but
  their own.
- The **owner** also renames the server, sets its picture, decides whether
  members may create invites and how many sounds of their own each role may
  keep, appoints admins, switches cases on and off, names the group that
  earns them (which decides nothing since the role `regular` does), gives
  cases away, and can hand the server over.

Who creates invites is a setting of the server: moderators and above, or
every member. What a member may do in one channel is not a role but a list
for that channel, with eight things that can be listed: `view`, `send`,
`react`, `attach`, `mention_everyone`, `manage_messages`, `speak`, `share`.
See [Who may see what](#who-may-see-what). A plain member whom a channel's
list lets manage messages deletes those of other plain members there, not
those of anyone above. There are no roles a server defines for itself; a
group is a named set of members that such a list can name, and gives no
authority.

### Bots

A bot is a member that is a program, and is told apart from people because
an admin said so, never because it did (feature `bot`; the reasons and what
is still to come are in [design/bots-proposal.md](design/bots-proposal.md)).
The owner or an admin states it in a signed action,
`{"k":"bot","user":…,"on":true}`, about a member below them who holds no
role; `on: false` takes it back. The member then carries `bot: true` in
`ready` and in `member` frames; of everyone else nothing is said.

- **A bot holds no role.** Marking someone who holds one is refused, and so
  is giving a bot one, the owner's included: the server is not handed to a
  program, a program moderates nobody, and it does not earn cases by being
  connected all day as a "Mitglied" would.
- **The mark belongs to the membership.** Leaving, being removed and joining
  again all end it, as they end a role.
- **It changes nothing else on the server.** What a bot may see and do is
  the channel lists, as for any member. The mark is for the people who share
  a server with it.
- **Said again, it changes nothing**: confirmed to who asked, not logged and
  not passed on. Moderators read the action in the audit log, since it is
  about a person.
- **Who added it travels with the mark** (feature `bot_invite`). A bot
  carries `bot_by`, the key of whoever stated it (by the action, or by
  making the invite it came in by), and `bot_at`, since when, in `ready`
  and in `member` frames, to everyone who sees the member: the mark is an
  admin vouching for a program, and whoever shares a channel with it
  should know who vouched. Both go with the mark, and are absent of a bot
  marked by version 17.
- **An invite for a bot** (`{"k":"bot_invite","expires_in"?}`, owner and
  admins) is for one use and lasts a day unless said, a week at most; an
  admin holds at most 20 that still work, counted with their other
  invites. It is answered with `invite {code}` like `invite_create` and
  listed with `bot: true` in `invites`; a server that does not know the
  action refuses it, so no client is handed a plain invite for one.
  Whoever is *newly admitted* by it (a stranger, or someone who left or
  was removed and comes back, which is a new membership) is a bot from the
  first moment, with no role, stated by the invite's maker; the use, the
  member, the mark and an audit entry `{"k":"bot_join","user","by",
  "invite"}` are written in one transaction. That entry is the server's
  word (`sig: null`, under the newcomer, who signed only the login); the
  maker's own signed `bot_invite` entry stands beside it. Someone who is a
  member already and presents it is let in as ever, unmarked, and the
  invite is not used. A banned key is refused before the invite is looked
  at. It lets in only while its maker is an admin or the owner, decided at
  the use, like every invite: an admin who lost the role opens no door for
  a bot, and gets it back with the role. An `--open` server, which needs no
  invite, takes one for a bot all the same, to mark the program; any other
  code there is ignored as before, and one that marks nobody (used, run
  out) lets the newcomer in unmarked, which their `ready` says.
- **What a bot reads** (`bot_reads {user}` → `bot_reads {user, channels}`,
  feature `bot_invite`, on the reads budget): the ids of the channels the
  bot may view, of those the asker may view, in the order of the list.
  Anyone may ask, since anyone may share a channel with it; nobody is told
  of a channel they cannot see, so an admin sees all of it and a member
  their part. Asked about someone who is no bot, the same answer as about
  nobody. A client cannot work this out itself: it knows only what it may
  do, not the lists.
- **Both clients draw a bot as a square** where a person is a disc, with no
  colour and no face, its name a tone back and followed by "bot", and list
  bots apart from people. The web client shows a bot's own picture in grey
  inside the square; the native client shows none. Neither offers a bot a
  role. The Rust core reads the mark only from a plain `true`: anything else
  a server writes there marks nobody and costs no frame.

#### Panels

A bot's message may carry a panel (feature `panel`): a short list of
blocks that the client draws in its own design, with no colour, size,
picture or markup of the bot's. The wire is fixed in
[design/bots-proposal.md](design/bots-proposal.md) §12; the numbers and
the rules for a text and an id are in `proto::panel`, which the server and
the Rust core both take.

```
meta: {"ui": {"v": 1, "blocks": [ … ]}}            1 to 6 blocks
{"k": "fields",  "rows": [[label, value], …]}       1 to 8 rows
{"k": "status",  "state": "idle"|"busy"|"done"|"failed", "text": text}
{"k": "buttons", "items": [{"id", "label", "tone"?: "danger"}, …]}   1 to 5
{"k": "choice",  "id", "label", "options": [{"id", "label"}, …]}     2 to 12
```

- **The server checks all of it** in `check_meta`, on `send` and on `edit`,
  in channels and in conversations: no key and no kind that is not written
  down, `v` the number 1, at most two blocks of buttons and two of choices,
  a label 1 to 40 characters and a value or status text 1 to 120 (no
  control character, not white space alone, nothing that turns the line
  around or breaks it), an id 1 to 32 of `a-z0-9_-` and different from
  every other id of the panel, and a text beside the panel that is not
  empty, since a client that draws none shows that. Then, from the
  database at this request, that the author is marked a bot. It refuses
  with "Invalid panel." or "Only a bot sends a panel." (`bad_request`) and
  otherwise stores and passes on `meta` byte for byte, as signed, on the
  budgets of any message. A panel changes by a signed edit, which may also
  drop it; an edit by someone whose mark was taken away cannot keep or add
  one. An ephemeral message carries no panel: its `meta` holds files only.
- **What was stored stays stored.** When the mark goes, the panels of that
  member's messages are not taken out of the database; clients stop
  drawing them, which is the rule below.
- **The Rust core** reads a panel (`State::panel`, typed as
  `core::panel::Panel`) only from a message whose signature held and whose
  author is marked a bot now, with a text that is not empty. It holds a
  server to the same bounds: a panel that breaks any, or a block of a known
  kind in the wrong form, is no panel; a block of a kind it does not know
  is left out and the rest kept; nothing left is no panel. A bot on the
  core sends one with `Handle::say_panel` and changes it with
  `Handle::edit_panel`, which refuse what the server would.
  `bots/example` is such a bot.
- **Pressing** is feature `press` ([Presses](#presses)). Where a server
  does not list it, buttons and choices are drawn and cannot be pressed.
  Each client draws them as the specimen page has them, in work of its
  own; the native client from `State::panel`.

#### Presses

Someone presses a button of a bot's panel, or chooses an option of its
choice, and the bot is told who did, signed (feature `press`). The wire is
fixed in [design/bots-proposal.md](design/bots-proposal.md) §13.

```
press      {channel, msg, button, id, ts, sig}           presser → server
press      {channel, msg, button, id, ts, from, sig}     server → the bot's connections
press_sent {id, to}                                       server → the presser's connection
```

- **Signed** by the presser as
  `schatter-press-v1\n{server_id}\n{channel_id}\n{msg_id}\n{button_id}\n{press_id}\n{ts}`
  (`proto::press_payload`). A choice is pressed with the id of its option.
  Naming message and button keeps a server from turning one press into
  another or pressing in anyone's name.
- **The server checks every field** before it looks anything up: the id as
  a message id, the channel as 1 to 64 hex digits, the message as an id,
  the button as a panel id, the time within ten minutes of its own clock
  (`proto::PRESS_SLACK_MS`), the signature. Then, from the database at this
  request: the presser may view the channel or is one of the two of the
  conversation, the message is there in that channel and is not the
  presser's, its author is marked a bot now, and the panel in its stored
  `meta` is sound and holds the button (`press::pressable`). All of that is
  refused in the same words as a message that is not there, so pressing
  tells nobody what they may not see. A timed-out presser presses nothing;
  a bot that blocked the presser is not reached.
- **Nothing is kept or logged.** The press goes to the bot's connections and
  nobody else's; `to` is how many took it, 0 when the bot is not connected,
  and nothing is queued for later. It costs a press of the member's budget
  (`presses`: ten, then one a second), every well-formed attempt alike.
  Replays are not refused here, since nothing is kept to know them by: the
  time bounds them, and the bot is held to cope.
- **The Rust core** passes a press on only when the presser's signature
  holds over exactly what it names, the time is within ten minutes of its
  own clock, and it is the first time this session sees that presser's id
  (`press::Seen`, 4096 at most). `State::press` says whether it is for this
  bot's own signed message and a button or option its panel holds, and
  which (`press::Pressed`). `Handle::press` sends one. `bots/example`
  edits its panel for each press and names who pressed; what one person
  stopped, nobody else may undo.
- **The web client** sends a press where the server lists `press`, for a
  bot's panel that is not its own: the pressed button (or the choice) takes
  the accent and the waiting indicator; the other buttons of that panel
  wait. It ends with the bot's edit of that message or a new message of the
  bot in that channel, at once in "*name* is not connected." when `to` is
  0, and in "No answer from *name*." on a refusal or after 15 seconds.

**How far along** (feature `progress`, the wire in
[design/bots-proposal.md](design/bots-proposal.md) §14.1): a panel may
hold one block `{"k": "progress", "at": n, "of": n, "since"?: ts}` of
whole seconds, `of` from 1 to a day (86 400), `at` from 0 to `of`, and
`since` a time as the server writes one (unix ms, 0 to `MAX_TIME_MS`).
The server refuses anything else, a fraction or a sign included, and a
second progress, in `check_meta` with the rest ("Invalid panel."). With
`since` a client counts on from `at` by its own clock, so that a bot
sends no edit per second (the day's text would not have room for one,
`docs/design/bots-media-spike.md` finding 9); without it the bar stands.
What is shown is `at` plus the whole seconds since `since`, never less
than `at` and never more than `of` (`proto::panel::progress_at`, in
saturating integers; `progressAt` in the web client), so a `since` in
the future holds the bar and one long past shows the end. A clock waits
only for a `since` at most a minute ahead (`Progress::moving`,
`progressMoving`). Clients from before this step leave the block out as a
kind they do not know and draw the rest. The web client draws a thin bar
and the two times in `--text-2`, with one timer for every bar on the
page, running once a second only while a moving bar is in sight and the
tab is visible; under reduced motion the bar does not glide between
seconds. The core reads it as `Block::Progress(Progress)` and builds it
with `Panel::progress`.

**A panel that stays** (feature `kept`, §14.2): a person keeps a bot's
message with a panel at the top of a channel's writing by a signed
action, `{"k": "keep", "channel": …, "msg": …, "on": true|false}`, and
the message shows there in its newest edit, so the bot changes it by
editing as ever.

- **Who keeps:** a member who is not a bot and not timed out, may view
  the channel and may manage messages there, all from the database at the
  request. The bot never keeps its own, nor anyone's: what stays in sight
  of a room is decided by who looks after the room. Whoever may not view
  the channel is answered as if it were not there; the rest without the
  right are refused (`forbidden`).
- **Where:** text and voice channels, not a conversation between two,
  which nobody looks after and where each message is seen anyway.
- **What:** a message of that channel, not deleted, whose author is
  marked a bot now and which carries a panel. One per bot and channel
  (keeping another of the same bot replaces it), at most three per
  channel (`proto::panel::MAX_KEPT`). The table `kept` holds a row per
  bot and channel, so it has an end with the channels.
- **What changes nothing tells nobody:** keeping what is kept, or letting
  go of what is not, is confirmed and nothing else. What changes is
  logged, signed, as about the channel (admins, and moderators who may
  see it, read it), and the whole list goes to everyone who may view the
  channel as a `kept` frame.
- **It ends** with the message (a deletion or a purge), with its panel (an
  edit without one), with the mark, with the membership and with the
  channel; every way of ending one deletes its row, and reading the list
  joins against the messages and the members, as a net under them. An
  ending is not announced and not logged: who could see the panel saw its
  cause, and every client lets go of it from that frame.
- **How clients learn it:** not in `ready`. `kept_get {channel}` (on the
  reading budget, refused for a channel one may not view and for a
  conversation) is answered with `kept {channel, messages}`, at most three
  messages, the one kept first first, as messages are carried everywhere.
  The web client asks for the channel it opens, and again after each
  `ready`.
- **The core and the clients** take from `kept` only what they would draw:
  at most three, for a channel they know (not a conversation), each a
  message of that channel, signed, by a member marked a bot now, with a
  panel, one per bot; a longer list is not read at all. They follow its
  edits (checked against its author), and let it go on `deleted`,
  `purged`, an edit without a panel or not signed, a `member` frame that
  takes the mark away or says the bot is gone, and `channel_deleted`. The
  core gives it as `State::kept(channel)`; `Handle::ask_kept` asks and
  `Handle::keep` keeps or lets go. The web client draws the kept panels
  above the messages, a tone apart, with the bot's square, "bot" and
  "kept here", each folding to one line (the reader's choice, per channel,
  in this browser); a bot's message with a panel offers "Keep at the top"
  or "Let go" in its toolbar to whoever may.

#### Commands

A bot may declare commands (feature `commands`), and a command is a
message. The wire is fixed in
[design/bots-proposal.md](design/bots-proposal.md) §15; the numbers and
the rule for a name are in `proto::command`, which the server and the Rust
core both take.

```
commands_set {ts, commands, sig}   ─▶   commands_ok {ts}
  commands: {"v":1,"list":[{"name","desc","args"?:[{"name","kind","need"?,"options"?}]}]}
  signed:   schatter-commands-v1\n{server_id}\n{ts}\n{commands}
bot_commands {channel}             ─▶   bot_commands {channel, bots:[{bot,ts,commands,sig}], more}
send, meta {"cmd": {"bot", "name", "args": {name: value}}}       nothing else in meta
```

- **Declaring.** Only a member marked a bot now, a list of at most 20
  commands (names 1 to 24 of `a-z0-9`, different; a description of 1 to
  100 characters by the rule of a panel's text; at most 4 arguments, of
  `text`, `number`, `member`, `channel` or `choice` with 2 to 12 options),
  16 kB at most, no key that is not written down, signed by the bot at a
  `ts` later than the one stored. The bot's signature lets a client check
  that the list is the bot's and not the server's alone. Stored one per
  bot as signed (`bot_commands` table); the same bytes again are not
  written again and go to nobody; an empty list takes the commands away.
  What is well formed costs the budget `commands` (4, then one a minute).
  The list goes when the mark goes, when the bot leaves or is removed.
- **Asking.** For a channel or conversation the asker may see now (any
  other is refused like one that is not there): the lists of the members
  marked a bot now that may see it now, at most 16 by id, with `more`
  past that, on the budget `reads`. Not in `ready`, and nothing is pushed
  when a list changes: the client asks whenever the palette opens, and
  once when it draws a command in a place whose lists it does not have.
- **Running.** A message whose `meta` is `cmd` alone, signed like any
  message; who may send may run. After the signature the server checks
  from the database that the bot is a member marked a bot now who may see
  the place and has a command of that name ("Command not found."), and
  that the arguments fit the list stored now: declared, the needed ones
  there, a text of 1 to 200 characters, a number within 2⁵³ − 1, a member
  who is one, a channel the sender may see, an option there is ("Invalid
  command."). A command cannot be edited, into or out of one. An
  ephemeral message carries none. Holding `cmd` alone, it never carries a
  panel, so it can be neither kept nor pressed, a bot's own included.
- **The Rust core** passes on a list only when its bot signed it and it
  reads as §15 has it; a bot types a run with `command::Run::of` against
  its own list, only from a message whose signature held, never edited,
  meant for it. `bots/example` declares `/deploy` and `/roll`.
- **The web client** opens the palette when `/` starts an empty composer
  and the server lists `commands`; it offers only lists their bot signed,
  of a member marked a bot now. Chosen, a command's arguments are fields
  in place of the line. In a channel a command message is one quiet line,
  "*name* ran deploy staging", made from `cmd` as plain text, only from a
  message whose signature held, never edited, by someone not blocked, for
  a member marked a bot now, and fitting the bot's list where the client
  knows it; otherwise the text alone. In a conversation it is one's own
  message.

#### The assistant

`bots/assistant` is a bot on the core that answers when it is named in a
channel, and to every message in a conversation with it, by a language
model its operator points it at: an OpenAI-compatible chat completion
(what local model servers speak, so answers can be made on the operator's
own machine) or the Anthropic Messages API, both streamed. It needs no
protocol beyond panels and presses; how to run it is in its `README.md`.

- **It reads only where it was asked** (decision 8 of the proposal): the
  channel it was named in, which it can see since it got the message, or
  the conversation with it; never another channel. Of that place it asks
  `history` back from the question, to a window bounded in messages,
  characters and hours (each configurable, each with an end), and takes
  only messages whose signature held.
- **One message per answer**, a reply to the question (`meta.re`), that
  arrives by signed edits with a panel: a status, Stop while it writes,
  and when done two fields with what it gave the model, "Read: 38
  messages of #plans" and "Since: Monday 14:02 UTC", counted by the bot
  and its word alone. Stop is a press, honoured only from the asker; anyone else is
  told so in the panel. An edit keeps `re`, as the server demands.
- **Few edits.** An edit costs one of `messages` (8, then 2 a second) and
  its whole text, `meta` and 250 bytes of the day's text
  (`--text-daily-kb`). The bot edits when the text has grown by a quarter
  (40 to 400 characters), never sooner than a configured spacing (at
  least a second), at most 40 times an answer, and paces everything it
  writes to one each 0.6 seconds; a refusal for speed doubles its spacing.
  An answer of 3500 characters costs 13 to 20 edits and about 30 kB.
- **Its own budgets**, since every question may cost its operator money:
  one answer at a time per place, a bounded queue, questions per person
  and in all per hour; what is refused is said in a reply, to someone at
  most once a minute.
- **The model is given no tools** and its key comes from a file or the
  environment, never logged. The system prompt names who is who and quotes
  names and messages as data; an injected instruction can make the model
  say something, never do something. Its text is posted with no `at`,
  `all` or `here`, so it pings nobody.
- **Every byte from the model's endpoint is untrusted**: a bounded HTTP/1.1
  reader of its own (the head, a chunk's size line, the body, every read
  timed), a bounded event-stream reader, and a reader per kind of stream
  that ends the answer as failed on anything broken or a stream that stops
  without saying it is done. A long answer is cut at the length the server
  allows and says so.
- **Where answers are made** is stated by the bot itself, since the
  protocol has no note of whoever added a bot yet (Known gap 42): the host
  it sends to, or "a model on the machine this bot runs on", and the
  operator's note, in its first message of a conversation and in `help`.

#### In voice

A bot in a voice channel is an occupant like anyone: it needs `view` to
join and `speak` to be heard (`share` and `speak` to show a picture), and
the server treats it as a person in voice; the clients only draw it as a
square. What it plays it makes itself, since the core carries media and
makes none (`docs/design/bots-media-spike.md` measured that this works
through the server as it is). `bots/media` is what such a bot stands on:

- **A seat** (`seat.rs`) joins the channel **deafened** (a bot that plays
  never listens, and a deafened connection is given no lines for those who
  arrive, see [Voice](#voice)), starts a share if it shows a picture, and
  joins again by itself when the call breaks or the server starts it over,
  after waits that double from 1 to 30 s, within the member's `voice`
  budget; a call ended on purpose (removed, the channel gone, no access)
  is not joined again.
- **A clock** (`clock.rs`) maps media time to when it is due from one
  point, so nothing drifts, and a pause shows in the stamps
  (`send_voice_at`, `send_screen_audio_at`): a browser plays on after it
  instead of stretching the sound.
- **Decoding ahead** (`ahead.rs`) runs on a thread into a queue with an
  end; a pool bounds how many such threads one bot has.
- **Files** (`files.rs`) are those a signed message names, fetched from
  `/f/` with the bot's file key and taken only at the size and SHA-256 the
  uploader signed and of a type the bot plays: the server can withhold a
  file, not swap it.
- **Its panel** is edited when what it says changes, at most one edit per
  two seconds and a few thousand a day (`limits.rs`): every edit counts
  against the member's text of the day.

`bots/music` plays music files into a voice channel (symphonia, rubato,
libopus, no system library); what it does and what an admin must do is
its README. Its buttons are pressed (feature `press`), its panel says how
far along a track is (`progress` with `since`, so no edit per second),
and a press, words after its name and its commands (`/play`, `/pause`,
`/skip`, `/queue`, `/stop`, declared once it is marked) end in the same
action. Who may pause or skip for everyone is whoever is in that call and
may speak there, as the bot's state of the voice channel shows it
(not listen-only, not muted by a moderator); the panel names who did.

`bots/film` shows a film of the server as a screen share with sound
(H.264 constrained baseline and stereo Opus): it fetches the film in
pieces to disk (`http::get_range`), checked against its signed hash
before `ffmpeg` sees it, decodes it with two ffmpeg processes from the
same place and encodes with OpenH264 and libopus, on one clock that the
sound leads. It keeps one share running for every film and jump, so
each costs no `voice` budget; "Back 30 s" and "On 30 s" start the
decoders again at the new place, with a keyframe first; its buttons, words
after its name and its commands (`/play`, `/pause`, `/back`, `/on`,
`/stop`) end in the same action. It is its own
workspace, outside the repository's, because OpenH264 is compiled from
C++; it needs ffmpeg where it runs, films need the server's upload limits
raised, and OpenH264 built from source carries no patent licence (its
README says what an operator must know).

## Security notes

- The server speaks HTTPS itself (TLS 1.3 only: a client that has nothing
  newer than 1.2 is refused; certificate via ACME, your own, or
  self-signed) or sits behind a proxy that does. See [Encryption](#encryption).
  With a certificate browsers trust (`--tls-cert` or `--domain`) every
  answer carries `Strict-Transport-Security: max-age=31536000` (not for
  subdomains, which may be anyone's; not with a self-signed certificate,
  where browsers ignore it). An address under `/api/` or `/f/` that is no
  route answers a bare 404, not the app.
- Voice is encrypted hop by hop (DTLS-SRTP). The server can technically hear
  it, like every SFU without end-to-end encryption. Messages are stored in
  plain text on the server.
- The web client keeps the private key in browser storage, guarded by a
  strict content security policy (scripts only from the server binary; the
  one addition is `wasm-unsafe-eval`, which lets the page compile the
  WebAssembly of the voice gate and does not allow `eval`). A
  server operator serving a modified client could still steal keys of people
  who use *that* web client; the desktop app (`desktop/`) removes this: it
  carries its own copy of the client and loads no code from servers.
- No cookies and no ambient credentials exist, so the WebSocket endpoint
  needs no origin checks: a connection is worth exactly the key that signed
  its handshake.

### Clients are not trusted

Schatter is free software and its protocol is written down, so other clients
are a certainty: forks, scripts, bots, half-finished ports, and some written
to do harm. The server cannot tell them from the client in this repository
and does not try. It never relies on what a client would or would not do.
This is the first thing to hold a change to the server against:

1. **Every field of every frame is checked on the server** before it is used,
   stored or passed on: its type, its length, its range, its form. A check in
   the client is a convenience for the person using it and protects nothing.
2. **Everything has an end.** Every text has a longest length, every list a
   most, every number a range. Nothing a member can add to grows without
   one: not a table, not a list in `ready`, not a single frame.
3. **Authority is decided here, at every request,** from what the database
   says now. Not from what the client claims, and not from what was true
   when it connected.
4. **Whatever costs has a budget, and the budget is the member's.** What is
   stored, what goes out to others and what makes the server work is counted
   per member, across all their connections and across reconnects. More
   connections are not more of anything.
5. **What changes nothing tells nobody.** Asking for the state that already
   holds, or naming something that does not exist, is not written, not
   broadcast and not logged. That holds for the member's own other
   connections too: a name, a picture, a setting, a block or a policy that
   stands already is not echoed to them. A read mark that does not move is
   answered to the asking connection alone, with where it stands; a signed
   action that states what holds is confirmed to whoever sent it or
   refused in so many words ("Nothing to change."), and either way nothing
   else happens.
6. **No input ends the server.** Nothing a client sends is indexed, unwrapped
   or calculated with unchecked. A failure ends that request, at worst that
   connection or that voice session, never the process.
7. **What is passed on, an honest client can take.** The server is what
   stands between one client and all the others: it does not hand on what
   would mislead or break them (a time no browser can show or would round
   before checking a signature over it, a name that renders as another).
8. **Refusals say little.** An error's text is cut at 300 bytes and quotes
   little of what was sent; a frame that cannot be read is answered with what kind
   of fault it is and where, never with its text. What someone may not see
   is refused in the same words as what does not exist.
9. **Each of these is tested by breaking it.** A new request comes with a
   test in `server/tests/protocol.rs` in which a client does what the
   official one never would.

### The web client trusts no server

The web client holds a server to what the Rust core does (see
[The Rust core](#the-rust-core)), with bounds of its own:

- Every frame is read by `client/src/lib/frames.ts` before it is used:
  each field of its type, user ids 64 lower-case hex, channel ids
  lower-case hex of at most 64, message ids as `proto::valid_id` has them,
  times in range, no line break in a field of a signed string but its
  last, names by the server's rules (else the short id is shown), colours
  `#rrggbb` or none, and every list to an end. A frame that does not read
  is dropped whole; a frame of more than 16 Mi characters is not read.
- Signatures are checked by the rule `proto::verify` uses
  (`client/src/lib/verify.ts`): lower-case hex, canonical key and R, and
  neither of small order nor with a part of small order.
- A channel's log holds 2000 messages and logs of 24 channels are kept;
  what goes is fetched again when it is read. A message holds 64
  different reactions of at most 64 characters.
- It keeps at most 2000 channels, 10 000 conversations, the names of
  10 000 people who are not members, and 1000 ids of ephemeral messages
  that went; 256 inputs and messages wait for a game.
- A server that lets the client in and drops it within 30 s is tried
  again with growing waits, and given up on after 8 rounds, like one that
  cannot be reached.
- `client/scripts/hostile-server.check.mjs` and
  `client/scripts/hostile.check.mjs` run the real connection against a
  server that lies.

### Abuse resistance

The server is on the open internet; members are invited but not trusted.
What the rules above amount to today:

- **Connections.** Capped in total and per client address before any
  request is read, both how many are open and how many are opened in a
  minute (`--max-connects-per-minute`); an IPv6 address counts as its /64
  network, which is what one subscriber has. Bans of an address and the
  limit on joins count the same way. Request headers must arrive within 10
  seconds, TLS handshakes within 10, a piece of an upload within two
  minutes, and a connection is closed after 60 seconds in which the client
  neither sent anything nor took anything it was sent. HTTP/1.1 only: a
  connection that starts as HTTP/2 is closed.
  A connection that is kept open can ask over HTTP as often as it likes,
  and what it asks for needs no login, so requests are counted by address
  as well, however many connections they come over: 1200 at once and as
  many again each minute, a page that loads a picture for every member it
  shows included; past that the answer is 429. Pieces of an upload are not
  counted there: each needs a ticket, which a member was given on a
  budget of theirs, and a large file is a great many pieces. The
  count goes off with the limit on arrivals (`--max-connects-per-minute
  0`), and behind a proxy without `--trust-proxy` there is no address to
  count, as for connections.
- **One at a time.** A request is checked against the database and then
  changes it, and so is a login. The server deals with one of them at a
  time, from the first check to the last write, so that what was checked
  still holds when it is acted on: no message into a channel deleted that
  instant, no member out of someone banned that instant, no server handed
  to someone who just left. Letting someone in is one such turn, from the
  look at the ban list to the `ready` they are sent. Whoever waits for a
  turn waits without holding a thread, so what needs no turn (file
  transfers, the web client, voice) goes on meanwhile. A member stands in
  that line once, however many connections they send from, so everyone
  else waits behind as many requests as there are people ahead. What is
  said about a channel that is not there goes to nobody.
- **Requests.** Every member has a request budget that every frame they
  send counts against, a ping or a malformed one included; when it is used up
  the server stops reading from them, so a flood backs up into the sender's
  own buffers. Stricter budgets apply to what is stored or fans out to
  everyone: messages, reactions, renames, voice joins, muting, actions, new
  conversations, pokes (three, then one every twenty seconds), presses of a
  bot's panel (ten, then one a second), a bot's list of commands (four,
  then one a minute); and to what is large to put together: pages of history,
  messages by id, lists, the audit log, the files of a channel, who
  reacted, who is who (`members_get`), presence, member details, access
  lists, read marks. The budgets are the member's (`budget.rs`): their
  connections, at most 8, share them, and a new connection starts with what
  the last one left. Before it has logged in a connection may send eight
  frames and 16 kB in all, and has 20 seconds for it; past that it is
  closed. Connecting has a budget too, because every arrival is
  sent the whole server and told to everyone; it is counted before the
  database is asked, for every key the server holds budgets for. Being let in by
  a key that is no member has one as well (three times, then once in twenty minutes),
  because each time is told to everyone and logged with the leaving
  before it. Someone the server removed keeps their connections until
  what was queued for them is written, and those count as nobody's being
  here: whoever comes back meanwhile is announced like anyone who comes.
- **Nothing twice.** What asks for what is so already (a name, a picture,
  a group, a list, a timeout to the same time, a read mark that does not
  move, a sound or a server picture as it is) is neither written, passed
  on nor logged, not even to the member's own other connections. A read
  mark is answered to the connection that asked, with where it stands; a
  timeout, an access list or a group as it is is confirmed (`acted`), and
  a role, a voice mute, a group membership, a channel, the server's
  settings, tables or cases as they are are refused ("Nothing to
  change.", or the like); the rest needs no answer.
- **Sizes and ranges.** A frame is at most 354 kB. Every time a client names
  lies between 1970 and the last date a browser can show, so a signature the
  server accepted is one every client can check. A member blocks at most
  1000 people and holds at most 50 invites that still work (a moderator
  1000, of them at most 20 for bots); the lists of invites and of bans show the newest 1000. A server has
  at most 500 channels and 250 groups, a member is in at most 50 groups, a
  voice channel holds 50 people. A member is part of at most 100
  conversations in which nothing was ever written; opening one more lets
  the oldest of them go, which loses nobody anything. The list of who reacted to a message
  shows 2000 and says when there are more (`more`, which no client here
  reads yet). A thumbnail is at most 64 kB
  and 1024 pixels a side, as its file states it (PNG, JPEG, GIF, WebP;
  one that states no size is none), since everyone who sees the message
  is shown it unasked; of a GIF, as a picture or a card too, every
  picture in the file is held to the screen its header names, a thousand
  of them at most. Names of people, channels and groups hold
  nothing invisible; topics, reasons and file names nothing that turns the
  text around (they keep what belongs to writing: joiners, soft hyphens).
- **Text.** The budget for messages is per second, which says nothing about
  a day. What a member writes in a day, in messages and edits, is counted
  like their uploads and ends at `--text-daily-kb` (5 MB unless set).
  Every row counts as 250 bytes besides what is in it: a message, each
  person it pings (at most twenty by name; `here` one for everyone online
  it reaches, all of them counted), a reaction, an entry in the
  audit log. Only what is stored is counted, in the same turn or
  transaction as it is stored: a message or an action that is refused, a
  retry under the same id, a reaction that was there already, costs
  nothing. A day starts afresh only once the clock has passed the last day
  counted, so a clock set back gives nobody a second day. A member's actions are counted too, since they are kept for
  good with whatever else was put in them. Those of moderators and above
  are not, and leaving never is: having talked a lot must not be why
  someone cannot be removed, or cannot go. At
  most `--max-bans` bans are in force (10 000 unless set), since any key
  can be banned; one that ran out is forgotten when the next is made.
- **Tables.** At most 16 people at a table, 4 tables per member, 1024 on
  the server, 4096 bytes in a frame; base64 is checked for length before
  it is decoded and taken in its one spelling only. Every `table_join` and
  `table_send` asks the database whether the member may still see the
  channel and is not timed out; whoever cannot is taken off and told. A
  timeout takes the member off every table at once, as it takes them out
  of voice. When
  what someone may see changes (the resync), when they are removed, when
  the channel is deleted or the connection that sits closes, they are taken
  off at once. A member's table frames have a budget of their own (`tables`:
  20 at once, 10 a second, joins and leaves included) and so do the bytes
  they pass on (`table_bytes`: 32 kB at once, 8 kB a second, decoded), on
  top of `requests`; at a full table that is at most about 130 kB a second
  going out for one member. Nothing of a table is queued for a connection
  with more than 1 MB unread: it misses frames rather than being cut off,
  and a game finds the gap in its numbers. Joining a table one sits at
  from the same connection, leaving one one is not at, and switching
  tables to what they are tell nobody and write nothing.
- **Cards and cases.** Every field is checked here: a card's picture by
  its format, bytes, claimed size and shape; an item's id by its form
  before the database is asked; a gift's number and receiver; the group
  by whether it exists. What a member holds has an end (200 cases, 640
  items; the items are listed whole in `ready`, about 42 kB at most, and
  nowhere else), a gift is at most 10, a day earns at most 4. What a
  request about cases costs does not grow with what the member holds
  beyond one count over their rows (at most 640, by index, when opening):
  the frames it causes carry the change and never the list, and the
  server reads the list only to write a `ready`. Authority is asked of the database at each request: the
  owner's for the settings and gifts, each member's role at every look at
  who is in voice. Opening, wearing and throwing away draw on a budget of
  their own (`cases`: 20 at once, one every two seconds), the picture on
  `profile`, the two actions on `actions`. Asking for what already holds
  (the same picture, the item already worn, none while wearing none, a
  setting as it is) writes nothing and tells nobody; a row of `items`
  that is no item is not there to wear, and thrown away it goes without
  a frame, since nobody was shown it; the settings are
  refused in so many words, as with tables. Time is never taken from a
  client: no frame carries any, and the durations are constants in
  `cases.rs` that no flag, setting or request changes. A row of `items`
  that is no item (a tier or a heat out of range) is shown to nobody.
- **Set by the operator only.** These limits are start flags or environment
  variables. Nothing in the protocol changes them (`limits` only tells
  clients some of them), so no client and no role can loosen them. `--no-tables` (`SCHATTER_NO_TABLES`) is one of
  them in the same sense: while it is given, tables are off whatever an
  admin set, the `tables` action is refused, and the server does not list
  `table_switch`.
- **Memory.** Unsent data per connection is capped at 8 MB; a client that
  does not read what it is sent is disconnected. One with more than 1 MB
  unread is given nothing more that it has to ask for (every read named
  under Requests above), so
  asking and never reading keeps little. A connection has no buffers
  before a frame arrives that needs them, and ten seconds to send its
  first byte.
- **Who is in charge.** A timeout takes away deciding for others along
  with taking part, and leaving does not end it. Someone removed is taken
  off every access list (a list that named only them is left to the
  admins, never empty), and the invites they made stop working. An invite
  lets someone in only while its maker could make it again: a member, not
  timed out, and a moderator unless members may invite (an admin, for an
  invite for a bot); decided at each
  use, in the one transaction that takes the use and writes the member,
  so a use is never spent on nobody. A ban is lifted or replaced only by
  someone at or above the rank of who made it. A
  moderator reads in the audit log what was done to people and what was
  done in channels they can see; each entry records which channel it is
  about. A block holds for edits and reactions as for messages. An action
  id stands for one action: used again for another, it is refused, and
  said again in the same words it is confirmed again. A timeout also
  covers the soundboard and the server's picture; a moderator cannot
  disconnect or mute someone in a voice channel they cannot see, and is
  told the same as if that person were in none. Lifting a mute works
  wherever the person is. A sound for the soundboard is taken on its first
  bytes, and an MP4 is looked into as well: one whose boxes do not fit, or
  whose sample entry claims more than 2^18 frames a packet (what a decoder
  makes room for before it reads), is refused.
- **Voice.** Upstream media is capped per track (voice 640 kbit/s, screen
  video `--screen-max-mbit`), because everything a participant sends is
  multiplied by the number of listeners; every packet counts as its
  payload and 64 bytes, so empty ones are not free. Media is passed on
  only within the sender's channel, whatever tracks a receiver still
  holds, and only to connections that are up. A client has 20 seconds to
  connect and 15 to answer an offer, or it is disconnected; so is one whose
  connection has collected too many tracks (between 105 and 128 by weight,
  a video track counting as four: the size its answers then have; the
  exact number differs from connection to connection, so that people who
  joined together do not start over together), which then starts over. Joining
  costs everyone else in the channel a track, so it has a budget that is
  generous at once and small over time. A connection is told apart from an
  earlier one of the same session, so nothing meant for the one that left
  reaches the one that came back: no track, no numbering, no report from
  the engine. A peer starts 32 streams at once and one more every two
  seconds, 2048 in all, because the library keeps something for each. A
  stream counts only once a packet of it has passed authentication; ids
  that have not are kept on a list of 16, and the oldest is let go of, so
  someone who forges a participant's address can neither use up what the
  participant may start nor fill memory. A
  description of a client that names more than 272 streams or 256
  addresses is not read, since each one named is kept before it has sent
  anything (Firefox names a stream in every section of a description, of
  which a connection has up to 128, so the bound is two for each).
  A packet that carries more than 1400 bytes of media is not passed on:
  every listener's connection writes it behind a longer header into a
  buffer of fixed size, and one that did not fit there would end the
  listeners' connections, not the sender's. A stopped share
  is not watched anymore; the next one is asked for again. A share started
  again while it runs (to change codec) comes to its viewers on the tracks
  they already have: it costs them nothing and is not announced again.
  Only an answer to an offer the engine made is passed on to it, and the
  offers and answers waiting for the engine are capped at 16 MB; past
  that, joins are refused as busy. A `voice_join` whose offer is not a
  session description is refused before anyone is told of it. A person has
  one voice connection, and the engine is told of joins and leaves in the
  order they happened. Unauthenticated UDP packets are never answered, so
  the voice port cannot be used to reflect traffic. The engine has a
  thread and a clock of its own, so nothing else the server is busy with
  is heard in a call. It contains its failures per connection: should
  something a participant sends make the code that handles it panic (with
  overflow checks on, a number running over does), that participant is
  disconnected and joins again, and nobody else notices. A refusal to join
  or to share names what it refuses, so a client stops waiting.
- **Ephemeral messages.** They cost what a message costs from the budget
  for messages. What they send out is paid for besides, from a budget of
  the bytes that go out, base64 and frame included, counted once for each
  connection they go to (640 MB at once, then 256 kB a second): nothing is
  stored, but every copy goes out. The files are paid for when the message
  is sent, as full pieces would carry them; a piece that costs more than
  was paid takes the rest from the budget, and one the budget cannot pay
  ends the transfer (`stalled`). Files go only to others: sent to the
  sender's own connections alone, no transfer is opened. A member
  has two transfers of files going at most, the server 256, and a transfer
  that moves less than 4 kB a second past its first minute is ended. Nothing of a
  transfer is written anywhere; what is held is who it goes to and how far
  each file got.
- **Files.** A piece of an upload is read only for a ticket that exists,
  one piece per ticket at a time, and dealt with to the end even if its
  sender goes away, so nothing lies on disk that the quota does not count
  and one ticket does not hold memory on every connection. A member has
  four tickets open at most, and a share of the room for files
  (`--storage-member-mb`, a tenth of `--storage-quota-gb` but at least
  `--max-upload-mb` unless set; 0 for none): counted from the database at
  each `file_begin`, each file of theirs once, uploaded and not yet
  attached or attached by them, with their thumbnails and their open
  tickets, so it is theirs however they connect. An upload ticket lasts
  as long as its file takes at 64 kB a second, at least 30 minutes and at
  most 6 hours. Downloads with a member's key draw on budgets of the
  member's: 240 at once and 20 a second, refused with 429 past that, and
  their bytes 512 MB at once and 2 MB a second, which slows a download
  rather than refusing it. Download addresses are never
  passed on as a referrer.
- **Storage.** The data directory is created private to the server's user,
  and whatever the server writes is owner-only, also in a directory someone
  made beforehand with other rights (it says so at start): the database
  and its journal, certificates, uploads, backups. It contains the server's
  private key. The copy made before a migration gets its name only when
  it is complete.
- **Start.** Settings are checked before anything listens: an empty value
  counts as not given, a public URL has to be one, numbers are held to
  what can be counted. Where a setting switches a protection off (the
  limits per address behind a proxy, the HTTP request budget among them;
  a trusted header on a port anyone reaches; a 0 for
  `--max-connections-per-ip`, `--max-connects-per-minute`,
  `--text-daily-kb`, `--max-bans` or `--storage-member-mb`) the server
  says so at start, and so it does for `--only-features`. The claim link works for a day; a
  later start makes a new one, unless the server has an owner: then a
  link nobody used is simply gone. SIGTERM ends the server as Ctrl-C does.
  Malformed TLS handshakes are not logged: anyone can send them.
- **What keeps running.** The loops that carry voice signalling, renew the
  certificate and clean up every hour go on to the next round whatever
  one round ran into; a connection that ends is always forgotten; and a
  log that cannot be written (its reader gone) stops nothing, the
  shutdown included. A certificate renewal that has failed for a day, or
  a renewal loop that has ended, is logged as an error.

Known gaps, in the order they should be closed. The first four are about
who gets in; five to eight are what many members at once can still cost
the server; the rest were found reading the server and the clients
against the rules above (many in the review of December 2026, whose
reports are in `docs/review/`) and are smaller, or would need a change of
design. A gap that is closed leaves the list, and the others keep their
numbers:

1. A ban holds a key, and keys are free. What keeps a banned person out is
   that a new key needs a new invite, which is why the server records which
   invite each member came through, and that a ban can also refuse, for a
   day and in memory only, the network addresses the person is connected
   from when the ban is made: banning someone who is not connected refuses
   no address. Whoever gets hold of another invite from another address is
   back in.
2. On `--open` servers that gate does not exist. New identities are
   throttled there (three per address per hour, `--max-joins-per-hour` in
   total), which slows a flood and does not stop a patient one. An unlimited
   invite link in the wild has the same weakness until it is revoked.
3. A UDP flood at the voice port degrades voice for everyone; the engine is
   one thread. This is inherent to any UDP service without upstream
   filtering, but per-source limits would raise the bar.
4. The server key and all messages are in the database in plain text; a
   backup is as sensitive as the server.
5. The database is one connection behind a lock. Reading is cheap but not
   free: enough identities asking for history at once make everyone wait.
   Requests over HTTP are counted per address (1200 at once and as many a
   minute), which bounds one address and not many; a picture and a
   download each ask the database.
6. `ready` lists every member, and what changes what someone may see sends
   it again to everyone online. Fine for hundreds, not for tens of thousands.
7. The audit log only grows: by at most one entry a second for each
   moderator, which is slow and signed, but without an end; and by a
   member's leaving, which is free so that nobody is held on a server,
   as often as they are let in again: three times, then once in twenty
   minutes. It is kept whole on purpose, because a log with holes proves
   less.
8. The limit on new connections counts addresses. Behind a reverse proxy
   without `--trust-proxy` there is one address, the proxy's, and the limit
   is off, the budget for HTTP requests per address with it; the proxy has
   to do it. With `--trust-proxy` the server believes
   the header from whoever reaches its port, so the port must be reachable
   through the proxy only.
9. Whoever has many addresses (a /56 or /48 of IPv6 is 256 or 65 536
   networks) can hold every connection there is, each one kept alive by a
   byte a minute. Measured: 64 addresses at 64 connections each fill the
   4096 there are by default. Refusing costs too: 200 addresses that
   connect and drop as fast as they can are mostly refused, yet keep the
   server busy at more than a core and put an honest member's requests at
   475 ms at the 99th percentile. Only a limit on larger networks, or a
   firewall, helps.
10. Without `--domain` or `--public-url` the server does not know its own
    address and accepts a login signed for any. Another server can then
    pass a visitor's login on to this one and hold their session here. It
    reads what they may read, joins voice as them, and sends the frames
    that need no signature: a name, a picture, blocks, read marks, for an
    admin the soundboard, and for the owner the server's picture and the
    sound slots. It cannot write, react, delete or change the server
    otherwise in their name, which all take the key. The server warns at
    start. The changes to the server among these are written to the audit
    log under whoever sent them, but unsigned: the entry is the server's
    word, not the actor's, and a relayed session as above, or the server
    itself, can make one. Making them signed actions (`act`, with a file
    named by its hash) would end that.
11. A member's download key is one for all files, sits in every file
    address, and lasts as long as they are connected and ten minutes more. Whoever is given one
    address, or reads it in a proxy's log, can fetch what that member can.
    The web client opens a file's address, key and all, in a tab (Open
    original, a file's link): it then sits in the browser's history and,
    in the desktop app, the system browser's. A key per file that expires
    would end that.
12. Requests take turns, so everyone waits for those ahead. Measured on
    four cores with accounts asking for the largest pages of history as
    fast as their budgets allow: with 50 of them an honest member's
    request took 22 ms at the median and 44 ms at the 99th percentile,
    with 200 of them 175 and 374 ms (a login 179 ms), and not one request
    was refused, since the members' budgets together are more than one
    turn can serve. A budget for the whole server, or reading outside the
    turn, would bound that.
    What changes what people may see sends everyone everything at once,
    about 7 ms for each person online: an admin's burst of thirty such
    changes holds up chat, logins and voice signalling for a minute at 300
    online (not voice itself). Unsent data is capped per connection, but a
    frame that goes to many is held once and counted for each, so a
    connection that reads nothing holds about 60 kB of it, and is closed
    after 60 seconds of taking nothing. Kept for one alone are what it
    asked for, up to about 1 MB and one answer for every read, and
    `ready`. `ready` passes 8 MB,
    and nobody can log in, at some 6000 members who are each in 50 groups.
13. In the voice engine: every coming and going costs each other
    connection a track that the library never gives back, so one member
    going in and out as fast as their budget allows makes a channel start
    over about every twenty minutes; a participant who can forge source
    addresses can point their channel's media at a victim (inherent to
    ICE-lite); and every datagram is held against every connection in
    turn. A share started again while it runs costs its viewers nothing;
    the sharer's own connection gains a screen's lines (five) each time
    and starts over sooner. Someone who can forge a participant's source
    address can push that participant's stream ids that have not yet
    authenticated off their list of 16, an RTX stream that has only
    carried padding among them, whose retransmissions then need the MID
    header extension to be mapped again; it cannot use up what the
    participant may start, nor grow what the server keeps. The 272 streams
    and 256 addresses a description may name are counted for each
    description, not for the connection: over the fifty or so answers a
    connection gives before it starts over, they add up to some thousands
    of each kept. No description of a real Firefox is among the tests.
14. `seq` counts the messages of the whole server, and members see it on
    every message: they can tell how much is written overall, private
    channels and conversations included, though not where or by whom. And
    whoever knows the id of a message they cannot see (having seen it
    before losing access, say) can tell that it still exists: sending one
    with the same id is refused as a duplicate. The audit log's `seq`
    shows gaps where entries the reader may not see lie. Channel
    positions are server-wide, so gaps in them hint at hidden channels.
    `purged.since_seq` is the seq of one of the banned member's own
    messages. For a hash it already knows, the time `/f/` takes tells
    whether the file is still attached in a channel the asker cannot see.
    `/api/file/{hash}` serves soundboard sounds to anyone with the hash,
    without a key. `presence.active_at` is told to the minute and moves
    with activity anywhere, conversations included: over many minutes,
    two people who write to each other can be matched.
15. A moderator's ban can delete everything the banned person ever wrote,
    in channels the moderator cannot see as well. A purge of more than
    1000 messages goes on after the ban in batches of 1000, each in a turn
    of its own, held in memory: a restart in the middle ends it, and the
    moderator bans again with a purge to finish. The quota for files can
    be passed by one upload when two finish at once, and does not count
    pictures of members (256 kB each). A member's share of it is counted
    for each member, so two members holding the same file each pay for
    it. In the native client a moderator who is shown little of a long
    audit log cannot page past 5000 entries hidden from them in a row: the
    core does not read the `next` the server sends (`wire::Frame::Audit`
    has only `entries` and `more`), and the client goes on from the last
    entry it was shown. Whoever presents a claim link in the very instant `--reset-owner`
    replaces it is refused as the owner, but was written down as a member
    first and stays one without an invite; they held a link that would
    have made them the owner.
16. Names may still be made of stacked combining marks, the emoji check
    lets through a few sequences that look alike or like nothing, and
    `meta` carries whatever else a client puts in it, up to its 4 kB.
17. The login is signed for a server and a host name, not for the TLS
    connection it travels in. A browser's certificate check makes up for
    that. A client that trusted the server's key instead of a certificate
    (roadmap step 3) could have its login passed on by whoever sits in
    between, as in gap 10 and whatever `--public-url` says. Binding the
    login to the connection (a TLS exporter in a new signed string, for
    clients that can read one) closes it; the Rust core checks
    certificates until then.
18. Outside the server itself: the base images are pinned by digest and
    pnpm by version, but the Debian packages the image installs are those
    of the day it is built. Releases are not signed; `SHA256SUMS` lies
    next to what it sums, so it shows a broken download and not a
    replaced one. Build provenance is attested only while the repository
    is public: GitHub offers no attestations to a private one without
    Enterprise Cloud. The desktop app installs a package on its user's word
    from any server it is connected to, checked only against the hash that
    same server gave: a server someone joined can hand them a program that
    then holds their identity for every server, if they press "Update" on
    the notice that names its host. A release key the app knows, and a
    signature the server passes on, would close it. A certificate given
    with `--tls-cert` is read once. With `--domain`, a renewal that keeps
    failing is only in the server's log (an error once it has failed for a
    day, or when renewal stops); nothing tells the owner in the client,
    and the server does not track how long the certificate has left. With
    `--domain`, the handshake by which the certificate authority checks the
    domain is answered by the ACME library, which also takes TLS 1.2 there;
    it carries a certificate made for the check and nothing else.
19. Ephemeral messages are kept by nobody, which is not the same as being
    secret. They pass through the server in plain text (TLS on the way, no
    end-to-end encryption), so a server operator who changes the code can
    read and keep them; a recipient can save the file or copy the text.
    `eph_sent` counts the people who may see the channel and are
    connected, any who blocked the author included, not people who saw it: web clients older than `eph`, and native clients
    and cores from before it, drop the frames unread.
    A recipient too slow for the sender is dropped rather than waited for
    beyond 15 seconds, and the server holds up to 1 MB per recipient before
    it waits; with 8 MB files that is a lot of bandwidth that can go to
    waste on one who then falls behind. A message with files to a channel
    where everyone online has blocked the author is ended at its first
    piece with `nobody`; an author who sends files there often can tell
    that from recipients who happen to leave.
20. A poke is signed but not bound to a time: a server can pass one on
    again later. The web client rings once for an id while the page is
    open, the native client while it runs (of the last 200 ids); after a
    reload or a new start either would ring again.
21. Tables (see [Tables](#tables)), checked against the rules above, leave
    these open. Every relayed frame waits for the server's one turn like
    any request, so a full table adds to gap 12 (10 frames a second per
    member at most). The 1024 tables of a server are shared: 256 members
    at four tables each fill them, and nobody else can make one until
    tables go. Whoever can see a channel and learns a table's id (every
    invitation names it) can sit down at it; which seats play is the
    game's business, and both clients take the first who sat down, as
    many as the invitation says play, so someone who joins before the one
    invited takes their seat. A table whose invitation says more play than
    ever sit down waits, and its game never starts.
    Every resync checks every seat against the database, up to 16 384 of
    them. A client that misses frames (more than 1 MB unread, a full
    queue) cannot catch up yet: both clients stop the game at the gap,
    as they do after a lost connection. Neither ends a game when the
    other player leaves the table: pool waits for their shot;
    Schrottdrift's other players end the turn of one who is silent for 30
    seconds, by a clock nothing checks (`games/schrottdrift/README.md`
    says what else a changed client could do to a match). The web
    client checks a module's imports and exports, not the instructions
    the native host refuses (floats, SIMD, threads, a start function): it
    runs only the module it was built with, which the native host takes.
    A call that loops holds the browser's worker for up to 3 s before the
    page ends it, where the native host stops one after its 20 million
    units of fuel (some 8 to 25 ms); the browser counts what the imports
    do in the same units and stops a call whose imports come to more, but
    it cannot count instructions. Any seated player can stop a game for
    everyone at any moment by saying a wrong state hash; every client then
    says the games differ, as for a real difference. A game's messages are
    signed for the server, the table's id and the module, not for the one
    game or its channel, and every player's count starts at 1: a hostile
    server that kept an earlier game's messages can replay them, in their
    senders' names, at a game at the same table id with the same module,
    later or in another channel. An honest server cannot be made to, as it
    sets `from` itself. Closing it needs a `schatter-game-v2` seal that
    names something the seated players make fresh for each game.
22. The list of notifications behind the web client's bell is made of
    what reaches an open page. A reaction given while no page was open, or
    to a message of one's own that page never saw (older than its last 500
    of them, or written only on another device that the page never loaded
    history from), is not listed; nor is a mention or a direct message that
    came while no page was open (the unread counts of `ready` still show it).
    Closing this needs the server to keep, for each member, what was done
    to their messages, on a budget and with an end, and a feature to ask
    for it. Two tabs of one browser each keep their own list and write it
    over the other's.

23. What is written in a voice channel (`voice_text`) goes to every
    connection that may see the channel, and a server cannot tell which
    client is behind one. A client from before the feature (an older
    desktop app, the native client, the Rust core's users) is sent those
    messages and, in `ready`, the mentions it has not read there, and has
    nowhere to show them: an older web client counts such a mention in
    the tab's title and notifies about it without a place to read it.
    Closing this needs clients to say what they understand when they log
    in, which the handshake does not carry.

24. Cards and cases (see [Cards and cases](#cards-and-cases)) leave these
    open. The native client shows none of it: no uploaded picture, no
    item, no cases; the core reads the frames and the program ignores
    them. There is no trading and no giving an item to someone
    else. Earning asks only that a member with the role `regular` or
    above is in a voice channel, alone too (`NEEDS_COMPANY` is off): one
    idle connection in an empty channel earns four cases a day, and
    nothing checks that anyone speaks. Time is counted in
    steps of 20 seconds from who is there at both ends of a step, so up
    to 20 seconds at each end of a stay are not counted, a restart loses
    up to 40, and someone who leaves and comes back between two looks is
    counted as if they had stayed. At the day's four cases, and while
    holding 200, counted time is dropped, not kept. The day is UTC
    for everyone, whatever their own midnight is. Cases and items stay
    with a key that left or was removed, and are there again if it comes
    back. A gift is in the audit log, so admins can read who was given
    how many; moderators cannot. An item is the server's word and
    nothing proves it was rolled fairly: whoever runs a changed server
    can hand out any item, as they can any picture. `skin` and `card`
    come with every member in `ready`, about 60 and 75 bytes each, which
    adds to gap 12; and a member's own items come with every `ready` of
    theirs, up to about 42 kB, also with the ones the server sends when
    what they may see changed (a role, a group, a channel), where a
    change of a few bytes would do. The budget for opening, wearing and
    throwing away is twenty at once and then one every two seconds, and
    there is no request for several at once: opening 200 cases takes six
    minutes and throwing 640 items away twenty-one. A client that
    refuses a `cases` frame (which an honest server gives it no reason
    to) keeps what it had until the next `ready`; it does not ask for
    one. A client from the first version of the feature, where every
    `cases` frame listed the items, refuses every such frame of this
    server; that shape was never on `main`. A client from before the feature ignores all of it;
    one talking to a server without it is told nothing and, keeping to
    `features`, asks for nothing.

25. Files of ephemeral messages pass through 256 slots for the whole
    server, two per member. Files go only to others, and a transfer that
    moves less than 4 kB a second past its first minute is ended, but 128
    members who send to each other at that pace hold every slot, for 15
    minutes at a time, at a cost to each of well under a megabyte a minute.
26. A member who may write in a channel with an access list can learn
    whether a given member may see it: a signed message that mentions them
    is refused if they may not, and stored, pinging them, if they may.
27. The server looks into an MP4 sound of the soundboard (its boxes, and
    how many frames a packet its tracks claim), but takes every other
    sound format on its first bytes, and does not check sounds stored
    before it learned to: what a client decodes it must still hold to its
    own limits. A download is saved under the name it was attached as,
    which its uploader chose: an extension that does not fit the file's
    type is not corrected.
28. A removal is the server's word. The Rust core applies every `deleted`
    and `purged` a server sends, signed or not, since a server can
    withhold a message anyway; it remembers in `Log::removed` whether each
    was signed, but no client shows the difference, so a message the
    server took away looks like one its author deleted. `purged` names no
    signed action at all: the ban behind it is a signed `act` in the audit
    log, but no client can tie the two together. The web client takes any
    valid deletion signature as a deletion: who may delete a message is
    decided by roles and access lists a client knows only from the server.
29. A signature proves that the author wrote a version of a message, not
    that it is the latest. Neither client takes an edit older than the
    one it shows within a session, but a page of history replaces what it
    holds, so
    after a reload a server can show any earlier version, the original
    text included, as verified. Once a message was edited, the
    time of its first writing is not checked either. Closing this needs
    signed edit chains, or the author's client remembering its own latest
    edit.
30. The web client refuses a signature by a key that has a part of small
    order, which no key made from a seed has; `proto::verify`
    (`verify_strict`) can take such a signature, and the server lets such
    a key log in. A member with such a key would show as forged on the web
    and as signed in the native client, and could split a table of web and
    native players. The server could refuse these keys at login.
31. Smaller, by part, as the review of December 2026 left them.

    In the server: one slow recipient who stays just behind holds an
    ephemeral transfer to about 13 kB a second for everyone, and a limit on
    that would cut off honest slow links first. That a connection with
    4 MB unread is sent no further piece is tested by nothing. Of a WebP
    thumbnail the size its header states is read, not what its picture
    data says. `cases_group` is still set, logged and sent and decides
    nothing. A thread of the voice engine indexes its lists by numbers it
    counted itself; no lint holds it to checked access.

    In the Rust core: the signed strings of `proto` do not refuse a field
    that holds a line break; every caller has to check its fields first,
    as the core and the server do. A server can make a client check up to
    1000 signatures for each frame it sends; how many in a second is
    bounded only by how fast it sends. A channel a server lists under the
    id of a conversation it does not list is taken as a channel. An
    ephemeral message is remembered as taken for as long as the program
    runs; one started again while a server could still hand it out shows
    it again, for what is left of its signed time.

    In the web client: `members`, `presence`, `member_info`, `invites`
    and `bans` frames nobody asked for are taken: they replace or add to
    what it shows, held only to counts. The address of a file is still the
    link behind its tile, so opening it in another tab or saving the link
    fetches what was not held against the signed hash, as does a file over
    64 MB and everything in the file browser, whose list is the server's
    word. Two who bear one name are told apart in the member list, above
    messages and in ephemeral messages, not in notifications, mentions,
    reply previews, voice or pokes, and look-alike letters of different
    scripts are not caught. A link is shown with its typed text, apart
    from a host that is not ASCII, which is shown as `xn--…`: an address
    with a user name in it (`https://bank.example@evil.example/`) is shown
    as typed, and goes to the host after the `@`. The pages' content
    security policy keeps `style-src 'unsafe-inline'`, pictures and media
    from any `http:` or `https:` host and `connect-src *`, since pictures
    and servers are anyone's, so what a server gives is checked where it
    is used instead; a picture or sound from another host tells that host
    the user's address when it is shown.

    In the desktop app: the check of the packed archive does nothing on
    Linux (the fuses, the refusal of remote debugging and of the check
    switches in a packaged app are checked by `node desktop/check.mjs
    --packaged`, which the release runs on the AppImage it builds). Over `http://` the app
    reaches what is one's own by its address or name (private and
    link-local ranges, 100.64/10, a name without a dot or under `.local`,
    `.lan`, `.internal`, `.home.arpa`, `.fritz.box`) and nothing else,
    with no way to say "this one too": a server at home under a name of
    another kind has to be given HTTPS or one of those names. The build
    tools carry six advisories of moderate weight, none in what is
    shipped (`minimatch` under `electron-builder`, for which no compatible
    fix exists); `tar` is held to 8.0.5 by an override in
    `desktop/package.json`, since `electron-builder` asks for 7.

    In the native client: what is sent to a server for the call (joining
    it, its state, the screen, watching), for tables (joining, leaving, a
    game's moves) and an ephemeral message itself are still awaited on the
    network thread, so a server that stops reading while one of these is
    sent holds the other servers for as long as its connection may stay
    silent (about 70 s). A download is held in memory until its hash is
    checked, at most two at once, each no larger than the size its message
    signed (and 2 GB); it is not streamed to the file. Under Wayland a
    screen share's portal dialog cannot be cancelled while it is open. On
    X11 and Windows a shared window is read from the screen where it
    stands, so whatever lies over it is shared too; the share menu says
    so. A screen the server takes away is known by a rule that was tested
    alone, not through a call. With more than 400 pictures in a log the
    oldest are fetched again in a circle; with more than 256 MB of
    thumbnails the oldest stay blank until half of that is free again.
    `verify_memory.sh`, which measures this, has not run since the cache
    was last changed. The lockfile holds no crate with an advisory that
    the root lock has closed, but keeps `wasmi` 2.0.2 and `spin` 0.9.8,
    which were yanked.

    Around the code: the jobs `msrv`, `native-lock` and `docker` of
    `.github/workflows/ci.yml`, and `audit.yml`, had not run when this was
    written. The crowd fuzzer in `server/tests/protocol.rs` draws from one
    seed unless `SCHATTER_FUZZ_SEED` names another, and CI names none;
    `core/tests/damaged.rs` draws from a fixed seed; the libFuzzer targets
    in `fuzz/`, `fuzz-core/` and `fuzz-markup/` are neither built nor run
    by CI. Nineteen of the 49 kinds of frame have no case in
    `core/tests/hostile.rs` (among them `eph_piece`, `eph_end`, `files`,
    `file_ticket`, `presence` and `acl`).

32. That a member is a bot is the server's word and an admin's judgement.
    Nothing stops a person from running a program under a key nobody
    marked, so the mark says "an admin vouched that this is a program" and
    not "everyone unmarked is a person". Like a role, it reaches members
    unsigned: a server can show a square for anyone, and only who reads the
    audit log (moderators and above) can check that an admin signed it. A
    bot keeps the cases and the item it had when it was marked, and the
    owner can still give it cases. `bot_by` and `bot_at` are the server's
    word in the same way. An invite for a bot is a bearer token for a
    day or a week: whoever gets hold of it first comes in marked, and a
    person who does is shown as a program until an admin takes the mark
    away. A client that does not know the feature lists such an invite
    as a plain one for one use, without saying that it marks. What a
    bot reads is asked, not told: a card shows it as it was when opened.
    A former member who comes back by an invite for a bot is marked like
    a stranger.
33. A key that stands twice in `meta` is not refused. The server reads it
    with `serde_json`, which keeps the last; the Rust core does the same
    and the web client's `JSON.parse` too, so every client here reads the
    `ui` (or `re`, or `at`) the server checked. A client whose reader
    keeps the first could be shown a panel, a reply or a ping the server
    never looked at. Closing it means refusing a key twice at any depth,
    which `serde_json` cannot be asked to do.
34. A panel and the text beside it are both the bot's word, and nothing
    holds them to saying the same: a client that draws the panel and one
    that shows only the text can tell their people different things. The
    text is signed with the panel, so it is the bot's either way.
35. A press is checked by the bot, and the server keeps nothing of it, so
    some of what a press could be is left to the bot. A server can hand a
    press it saw to the bot again for as long as it is fresh (ten minutes):
    the core passes it on once a session, but a bot that connects again,
    or one with more than 4096 fresh presses, takes it again unless it
    keeps a `press::Seen` of its own across sessions. A server can also
    withhold a press, or tell the presser `to` 0 or more than took it;
    `press_sent` is its word alone. `State::press` knows only the messages
    in the bot's log, so a press of a panel the bot sent before it last
    connected is not recognised until the bot fetches that message, and
    `bots/example` does not. A press whose clock is more than ten minutes
    off the server's or the bot's is refused, by the server, or dropped,
    by the core, so a bot whose clock is off loses presses its server
    took. In the web client a choice presses on choosing, and a browser
    that fires `change` while the arrow keys move through a closed menu
    presses the first option reached; the waiting press keeps the others
    from going out. The native client does not press yet.
36. How far along something is, is the bot's word and each reader's
    clock. `since` is a time the bot names, not one the server checks
    against its own, and a client counts from it by a clock that may be
    off: two people can see different seconds, and a bot can say that
    something runs which stands. A `since` more than a minute ahead stands
    until something else draws the bar again.
37. Kept panels, as built in step 6. The bound of three a channel is
    checked before the action's transaction, as the bound of groups is,
    so two people keeping at once in a full channel can leave a fourth
    row; the list that is sent is cut at three, and the fourth is never
    shown. The `kept` frame sent to everyone on a change carries no
    reader's view (whether a message pings them, which reactions are
    theirs); the answer to `kept_get` does. An ending is not announced,
    so a client that drew a kept panel and missed its cause shows it until
    it asks again (after a reconnect it does). The native client draws
    neither progress nor kept panels yet; the core gives it both.
38. A command's text and its `cmd` are both the runner's word, and nothing
    holds them to saying the same: a client without commands shows the
    text, one with them draws the quiet line from `cmd`. Whether a run fits
    is checked against the list stored when it is sent; a list changed
    later can make old runs read as not fitting, and the web client then
    draws them as their text. The client checks a run against a list only
    for the place whose lists it last asked for.
39. A server can withhold a bot's list, or hand out an older one it once
    stored: the signature proves the bot declared it, not that it is the
    newest. Nothing is told when a list changes, so a palette open across
    the change shows the old one until it opens again.
40. Someone who shares and listens loses their share's viewers about
    every hundred arrivals in their channel: their connection is started over
    (`renegotiate`, see [Voice](#voice)), the share ends with it, and "a
    watch ends with the share", so everyone watching has to watch again.
    A sharer who is deafened (a film bot) is not started over by arrivals.
    Closing it for everyone means taking stopped lines back (the voice
    library recycles a slot only when the other side offers it) or keeping
    the watches of a share across a quick rejoin, which needs the web
    client to take a watch back it did not ask for anew.
41. A bot that plays was measured on one machine over loopback only
    (`docs/design/bots-media-spike.md`): not over a real network with loss,
    not with many listeners, not in Firefox or Safari, not for hours. What
    it says a track is (the title from the file's tags) is the uploader's
    word through the bot's, shown as plain text. A press of its panel
    from before it last connected is not recognised (it knows only the
    panel it sent on this connection), and it does not keep a
    `press::Seen` across connections; a press it takes twice pauses what
    is paused, which changes nothing. The film bot plays a film only once
    all of it is fetched and checked (at the server's 2 MB/s for downloads
    past the first 512 MB, a feature film takes minutes), and should its
    call be joined again after all, its share starts anew and viewers have
    to watch again. ffmpeg reads films anyone uploaded; it is only given
    files that hash to what their uploader signed, but a film made to break
    ffmpeg breaks it on the bot's machine.
42. The assistant (`bots/assistant`) is its operator's word in three ways
    nobody can check. Where its answers are made: the protocol has no note
    of whoever added a bot on its card ("Olivia's note" of the proposal's
    mock), so the bot states the host it sends to and the operator's note
    itself, in its first message of a conversation and in `help`. What it
    read: the line under an answer is counted by the bot; the server knows
    which channels a bot can see, not what it took. And which program runs
    under its key at all. Beyond that: the system prompt lowers the odds of
    an instruction injected in a message, it does not remove them (the
    model has no tools, so the most it can do is say something); its
    budgets live in memory and start afresh when it does, and count
    questions, not tokens; an answer cut by a lost connection stays as its
    last edit left it, with Stop that nobody takes; TLS to the model's
    endpoint trusts the usual authorities only, with no way to add a
    certificate of one's own (a local server is reached by plain HTTP on
    this machine or a private network instead); and an answer longer than
    one message is cut, not continued.

## Encryption

What protects what today, and against whom:

| | In transit | From the server operator | From a future quantum computer |
|---|---|---|---|
| Text, login, presence | TLS 1.3 | no — stored in plain text | yes, for recorded traffic: hybrid X25519MLKEM768 key exchange |
| Voice and screen shares | DTLS-SRTP, always | no — the SFU could decrypt | no — classical key exchange |
| Ephemeral messages | TLS 1.3 | no — passed on in plain text, though not stored | as text |
| Who said what | Ed25519 signatures | yes — cannot be forged | no — signatures could be forged once such a computer exists |

Notes:

- The post-quantum key exchange applies when the client offers it; current
  browsers do. The certificate itself uses classical signatures, as on the
  whole web, so a quantum attacker could impersonate a server in real time
  but not read what was recorded earlier.
- A certificate authority is a third party, tolerated because browsers demand
  it. It never sees traffic. The desktop app goes through the same
  certificates today; that it verifies the server key directly and needs no
  authority at all is **planned**.
- Signatures hide nothing, so nothing signed today becomes readable later.
  The risk is forgery in the future; the answer is hybrid identities
  (Ed25519 + ML-DSA). Every signed string carries a version prefix so this
  can be introduced without breaking existing identities. The cost is size:
  post-quantum signatures are 2–3 kB instead of 64 bytes, which matters on
  the low-bandwidth links scatter mode targets.
- End-to-end encryption (roadmap step 4) is where voice and stored messages
  get protected from both the operator and quantum attackers, by choosing a
  hybrid post-quantum ciphersuite from the start.

## Roadmap

Roughly in order. Each step is usable on its own.

1. **The vertical slice — built.** Identity, multi-server client, invites,
   text channels with history, drop-in voice, screen sharing, roles,
   built-in HTTPS.
2. **Everyday completeness — built, except cameras.** There is: editing and
   deleting messages, replies and reactions; mentions, read state kept on
   the server and notifications while a client is open; files in messages
   and a file browser; direct messages; per-channel permissions and groups;
   moderation (timeout, kick, ban) with a signed audit log. Also built,
   though this step did not name them: pictures of members and of the
   server, the soundboard, and who is connected and for how long. Not
   built: camera video, simulcast for screen shares, notifications while no
   client is open. What was built of which phase is in
   [design/everyday-completeness.md](design/everyday-completeness.md).
3. **Desktop and mobile apps.** A desktop app for Linux and Windows exists
   (`desktop/`, an Electron shell around the same client): a tray icon,
   keys for mute and deafen that work in other programs, system
   notifications, no code loaded from servers. Not built: push to talk
   while another window has the focus, the OS keychain for the identity
   key, server keys verified directly instead of via certificate
   authorities, a macOS package, mobile apps. A program that loads no
   code from servers and has no browser inside is begun as `native/` (Rust,
   Rune; 0.1.0 does what the web client does, in its design, on Linux
   and built for Windows); still to come there: push to talk while another
   program is in front, the OS keychain, server keys verified directly
   (Known gap 17), and macOS.
4. **End-to-end encryption.** MLS (RFC 9420) group keys per channel with a
   hybrid post-quantum ciphersuite; SFrame for voice so the SFU forwards
   ciphertext. Opt-in per channel, because it
   trades away server-side search and history for newcomers.
5. **Federation.** Built on the fact that identities and messages are already
   server-independent:
   - cross-server direct messages and friends, addressed by key and delivered
     via the servers a user lists in a signed profile;
   - shared channels replicated between servers as signed, hash-linked logs
     (server `seq` becomes a local view of a causal order);
   - membership and permissions as signed events, so authority can be
     verified by anyone, not just asserted by one server.
6. **Scatter mode** — see below.

## Scatter mode (planned)

Scatter mode is the answer to "what if the server, its domain, or the internet
between us is blocked?" A community should degrade gracefully instead of
disappearing. Three layers, from cheap to ambitious:

1. **Address independence.** Because a server is a key, it can publish a
   signed list of alternative ways to reach it — mirror domains, raw IPs, a
   Tor onion service — and clients try them in turn. No DNS or certificate
   authority has to cooperate. The regular transport is already a WebSocket
   over TLS on a normal web port, which is hard to tell from ordinary web
   traffic.
2. **Member relays.** Any member can run a small relay node. Clients that
   cannot reach the server directly tunnel through a reachable member. With
   end-to-end encryption in place, relays see only ciphertext.
3. **Mesh sync.** Since every message is signed by its author, any two nodes
   that hold part of a channel's log can reconcile it, in any order, over any
   link: a mesh network stack such as [Reticulum](https://reticulum.network)
   (LoRa, packet radio, local WiFi, I2P), Bluetooth between phones, or a file
   on a USB stick. Text first; such links carry a few hundred bits per second.
   Voice over mesh is realistic only as short push-to-talk clips with a
   very-low-bitrate codec, not as live rooms.

Scatter mode needs steps 4 and 5 of the roadmap (encryption so relays can be
untrusted; hash-linked logs and signed membership so nodes can verify state
without asking a server). What the current slice already guarantees so that
none of this requires a rewrite: key identities, key-addressed servers,
author-signed messages with client-chosen ids.

Which mesh stack to build on is an open decision; Reticulum is the leading
candidate because it is transport-agnostic and already key-addressed.
