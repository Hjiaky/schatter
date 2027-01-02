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
not a browser. See [The Rust core](#the-rust-core). `mls/` (`schatter-mls`)
holds [encrypted channels](#encrypted-channels-a-trial) for server
and clients alike, and the sealing that direct messages use already.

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
  the server's id and name, whether it is open, whether guest mode is on
  (`guests`, see [Guests](#guests)), its version, its `features`
  and the `limits` a client has to keep to.
- `ready` is everything this member may see, and no more: the channels they
  may view, the members, who is in voice, their own notification settings
  (`prefs`), the groups, their conversations that have messages (`dms`), whom
  they blocked, whether others may start a conversation with them
  (`dm_open`), the sounds their role may play (`soundboard`), the key that
  goes into the address of every file they fetch (`file_key`), for
  admins, how much room the files take and how much there is (`storage`),
  and what they have of cases (`cases`) with the group that earns them
  (`cases_group`; see [Cards and cases](#cards-and-cases)). A guest is sent
  less of it: see [Guests](#guests).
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
  owner (TeamSpeak's privilege key, as a link). Where that takes the server
  from an owner (`--reset-owner`), everyone online is told, and it is in the
  audit log on the server's word alone (`role`, `sig: null`).

### Messages

The author signs `schatter-msg-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{content}`.
`msg_id` is chosen by the client (and doubles as an idempotency key), `ts` is
the author's clock. The server verifies the signature, assigns a strictly
increasing `seq` (ordering) and a receive time, stores and broadcasts the
message with the signature attached. Clients verify signatures again on
receipt, so a compromised or malicious server can withhold or reorder messages
but not put words in anyone's mouth.

A message that was not confirmed (the connection went, the server refused it
or said nothing for fifteen seconds) stays where it was written, marked, with
its text, to be sent again or let go of, until the program or the page is
closed. That holds over a lost connection too, and its conversation stays in
the list although the server names none that has no messages. It may have got
through and only the confirmation not: it is known by its id. As the
connection is back the client asks for such ids (`messages_get`), and takes
one of its own that comes, by whichever way, for the one that waited, so that
it does not stand there twice. Sent again it is a new message under a new id,
sealed as any other: never in the clear where the first one was not. A client
keeps 100 such messages a server; the oldest that failed makes room
(`unsent.rs` in the native client, `makeRoom` in the web client's
`server.svelte.ts`, `chat.rs` in the Android app).

A message may carry `meta`: a compact JSON string with structured data next to
the text (what it replies to, whom it pings, which files it carries). It is then
signed as `schatter-msg-v2\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{meta}\n{content}`
and stored and passed on byte for byte, so no rules for canonical JSON are
needed.

Its files can go by themselves: `ttl` in `meta` says after how many seconds
(feature `files_ttl`, a minute to thirty days). The server deletes them then,
the message stays and says that they expired
([design/files.md](design/files.md), 6.2). Whoever opened one may have kept it.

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
with: a poke carries words like a message. While guest mode is on, a guest
pokes only people they have a conversation with. The text keeps what belongs to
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
kept for it, but for whom direct messages go to encrypted
([Direct messages, encrypted](#direct-messages-encrypted)).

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

The composer has a line of formats inside it, above the writing and a step
apart from it in tone (`--fill-hover`), folded away until its button is
pressed (the settings keep that). It holds one button for each format there
is and no other: bold, italic, spoiler, code, a code block, a quote. A button
shows what to type for its format, and types it around the selection when
pressed, or takes it away where it already stands (`lib/format.ts`). It
changes the text in the composer and nothing else: what is sent is what a
person could have typed. While the line is open, a draft with marks in it is
shown above it as it will be read, by the component that draws messages;
a draft of plain words is not shown twice.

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
  the author wants it shown, 10 seconds to a day. Photos lose their
  location data first, as uploads do, unless the setting is off: the size
  and the hash that are signed are those of what is sent.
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
  a conversation all of it is sealed where the other person can open it
  ([Direct messages, encrypted](#direct-messages-encrypted)), and files can be sent this way, which they cannot be as
  messages, because nothing is stored. A guest sends text this way and no
  files, in a conversation neither ([Guests](#guests)).
- The web client checks the signature, the time (an `eph` signed more than
  ten minutes ago plus its `ttl`, or more than ten minutes ahead, is
  dropped; one that was dismissed or ran out is not shown again while it
  could still count as fresh, and one handed out late is shown for what is
  left of its time: a server cannot hand one out again), the files'
  hashes, and holds at most 64 MB of incoming files, 128 MB of files in all,
  200 messages and 20 from any one author. It keeps everything in
  the tab's memory, counts the time down, and forgets it when the time is up,
  when it is dismissed, or when the page is reloaded. A sound or film among
  the files plays from there, and ends with its message. A notification for one
  never says what it says: the system keeps notifications longer.
- The Rust core checks the same before it passes one on: a signature that
  does not hold is reported as forged, one from another time is dropped
  (`ephemeral::fresh`), and a session passes each on once. It says until
  when one is to be shown, `ttl` from when it was signed and never longer
  than `ttl` from now (`ephemeral::until`), and remembers across sessions
  which were taken, for as long as a server could hand them out again
  (`ephemeral::Seen`, 4096 at most; past that the author with the most of
  them loses the one that ends soonest). It reads the list of files strictly
  and puts files together from their pieces, in order, within their
  signed sizes and 8 MB, checking each against its hash
  (`ephemeral::Incoming`). The native client holds them in memory like
  the web client (64 MB on their way in, 128 MB of whole files, 200
  messages a server), plays a sound or film of theirs from there on the
  players of the chat (`Cmd::PlayHeld`: a copy of 8 MB at most for each of
  the three) and ends it with its message, also in the large view, counts
  the time down from when the author signed
  it, shows each once while it runs even if a server passes it on again,
  writes a file only where the person saves it, and is written in with
  Ctrl+E.

### Direct messages, encrypted

What two people write to each other is sealed on the one's device and
opened on the other's (feature `dm_enc`). The server passes it on and keeps
it, and cannot read it. How it is made, against whom, and everything it does
not do is in [design/dm-encryption.md](design/dm-encryption.md); in short:

- **The key** follows from the two identities: X25519 of the Ed25519 keys,
  then HKDF-SHA256 with the server, the conversation and both ids in it.
  There is no key to hand out, and so none a server could swap for its own.
- **On the wire** `content` is the base64 of a nonce of 24 random bytes and
  the text under XChaCha20-Poly1305, and `meta` is `{"enc":1}`, with `re`
  where it answers something. The text is filled up to one of nine sizes
  first (128 bytes to 24 KiB). What it is (message, edit, ephemeral
  message), the server, the conversation, the author and the id are bound
  to it, so it opens as nothing else. What else a `meta` can say that is
  content (a bot's commands, an invitation to a game) goes inside. The
  author signs what is on the wire, as with every message.
- **Who can open it** says so once per server: `dm_key {enc, ts, sig}`,
  signed as `schatter-dmkey-v1\n{server_id}\n{enc}\n{ts}`, kept by the
  server and passed on with the member (`dm_key`). From the moment one of
  the other person holds, or a sealed message of the two opened, a client
  seals everything it writes to them, edits of older messages included, and
  **never goes back**: it remembers them on the device, and the conversation
  by its own id, and neither a member listed without the statement nor a
  server that no longer lists the feature changes that, nor one that leaves
  the person out and calls the conversation a channel. If the server then
  takes no sealed message, none is sent, and where it does not say with whom
  a remembered conversation is, nothing goes out at all. A device remembers
  4096 people a server, and past that everyone counts as remembered.
- **Ephemeral messages** in a conversation go the same way, and so do their
  files: the server is told the size and the SHA-256 of what it passes on,
  and the names, types and sizes of the files are inside.
- **What is shown.** The head of a conversation says "Encrypted" or "Not
  encrypted", and leads to the card of the other person, whose key is what
  there is to compare. In a conversation that is encrypted a message that
  came in the clear says so. One that does not open says that, and never
  shows what came instead. In a browser the start of the conversation says
  that the page itself comes from the server.
- **The server** takes `enc` in conversations only, with nothing beside it
  but `re`, and `content` only as base64 in its one spelling that decodes to
  one of the nine sizes. It counts the bytes as they are. A statement has to
  be signed for this server, newer than the one there is and not from more
  than ten minutes ahead, and has a budget of its own (three, then one a
  minute), since everyone is told. What is inside it cannot check; whoever opens it does (its form, no
  NUL, not empty, no file and no mention from inside).

It has no forward secrecy: whoever gets one of the two identity keys, at any
time, can read everything the two wrote that they have a copy of. And who
writes to whom, when, which of nine sizes, what answers what, reactions and
how far each has read stay visible to the server.

### Encrypted channels (a trial)

**A server lists `mls` only when it is started with `--trial-encrypted-channels`**, off by default, until
every client here can open such channels. Without it every frame below is refused as `unsupported`, no
encrypted channel can be made, and nobody is told of those there are. All of it is built on the crate `mls/`
(`schatter-mls`): the groups, the rules, what a device does, the sealing, what may leave a client, a
server in memory for tests, and the same built for the browser. Text only, so far: no files, games, voice
or titles. Why it is as it is: [design/channel-encryption.md](design/channel-encryption.md).

An encrypted channel is an MLS group (RFC 9420, suite `0x0011`: X25519 with ML-KEM-768, AES-256-GCM,
SHA-384, Ed25519) whose members are **devices**. Each epoch of the group gives the key its messages are
sealed with. Its id has **32** hex digits, chosen by its maker; every other channel and every conversation
has 24. A client treats such an id as encrypted whatever a server says of it
(`proto::is_enc_channel`).

All bytes are base64 in its one spelling. *generation* counts the groups a channel has had, from 1;
*epoch* the commits in one, from 0. Commit, welcome and info are `MLSMessage`s, a tree is a
`ratchet_tree`, a package a `KeyPackage`.

| From a client | |
|---|---|
| `mls_hello {key}` | once, after the first `ready`: which of its person's devices this connection is. Answered with `ready` again if there are encrypted channels to see, `mls_gone` for each one is no longer in, `mls_ready`, and the welcomes that wait, in this order. Until then the connection is told nothing of encrypted channels. Said again with the same key, by a window that goes on for another one, it is answered with `mls_ready` alone, in which no welcome is promised; with another key it is refused |
| `mls_device {key, kind, ts, sig, package}` | states a device (`schatter-device-v1`), or replaces its key package |
| `mls_device_del {key, ts, sig}` | takes one of one's own back (`schatter-device-del-v1`); the same statement is not taken again |
| `mls_packages {channel, users}` | the key packages of people a keeper is about to let in |
| `mls_group {channel}` | the public state, to join by oneself: one device at a time |
| `mls_log {channel, generation, epoch}` | the commits from that epoch on, in pages. It also says that a welcome for that epoch or an earlier one has arrived |
| `mls_commit {channel, generation, epoch, commit, info, welcome?, act?}` | the next epoch, out of `epoch`. `act` is an `act` frame without its `t`, done together with the commit or not at all |
| `mls_restart {channel, generation, state, sig, act?}` | a new group (`schatter-group-v1`) |
| `mls_bad {channel, generation, epoch, hash}` | "I cannot take this commit" |

| From the server | |
|---|---|
| `mls_ready {devices, channels}` | one's own devices, each with the SHA-256 of the key package the server has and when it was last here (`seen`); for each encrypted channel one may read `{channel, generation, epoch, mark, welcome?}` |
| `mls_state {channel, generation, epoch, mark, welcome?}` | the same of a channel that came |
| `mls_device {user, key, kind, ts, sig, package, gone?}` | to one's other devices |
| `mls_packages {channel, packages: [{user, package}]}` | |
| `mls_group {channel, generation, epoch, mark, state: {info, tree}}` | it is this device's turn |
| `mls_log {channel, generation, epoch, commits, cut?, restart?}` | the first was made out of `epoch`. Empty at the end. `cut`: the commit asked for is no longer there. `restart`, with every answer about a generation that is over: `{user, generation, state, sig}` of the one after it |
| `mls_commit {channel, generation, epoch, commit}` | to every device in the channel, its maker too: that is how it learns that it was taken |
| `mls_welcome {channel, generation, epoch, welcome, tree}` | to who was added; `epoch` is the one it begins at |
| `mls_due {channel, users, devices, act?}` | take these out, with the signed action behind it |
| `mls_stale {channel, generation, epoch, mark}` | a commit or a message was made under another epoch than this |
| `mls_restart {channel, user, generation, state, sig}` | a keeper began the group anew |
| `mls_bad {channel, generation, epoch, hash, user}` | to keepers |
| `mls_gone {channel, act?}` | one is no longer in this channel, or it was deleted: the signed action behind it (`acl_set`, `kick`, `ban`, `leave`, `channel_delete`). As it happens, and after each `mls_hello` for 90 days. A client checks the signature and what it says, and then counts the channel as ended (`Machine::ended`) and not as missing. Never one from before the person last came onto the list |

Two connections may be the same device at once. What goes to a device goes to both: `mls_commit`, `mls_state`,
`mls_restart`, `mls_welcome`, `mls_due`, `mls_gone`, and `mls_group` too, when its turn comes. `mls_ready`,
`mls_log`, `mls_packages`, `mls_stale` and errors go to the one that asked.

`mark` says which group it is that stands at that epoch: the first 32 hex digits of the SHA-256 over its
group context and, behind it, its confirmation tag, both as MLS writes them (`Outside::mark`). A server that
was set back can come to the same number with another group; a device that stands there with a group of
another mark says `Broken` (`Split`) and seals nothing until a keeper begins the group anew. A frame
without it does not read.

**When something is refused.** A commit or a restart is refused with an `error` whose `ref` is the channel's
id (`Machine::refused`); every other frame with the frame's name as `ref`. A commit for another epoch than
the current one is answered with `mls_stale` alone. A message, an edit or an ephemeral message that is
written under another epoch, or while somebody is still to be taken out, gets `mls_stale` and then an `error`
with the code `mls_stale` and the message's id: it is sealed anew at the next change of the channel's status,
without a word to the person.

**Seeing and reading.** Whoever is on the channel's list reads it. Owner and admins who are not on it have
its row in `ready`, with an empty `can`, no `last_seq` and no `read_seq`, and nothing else of it. The list is
`acl_set` of `view`, people alone (`u:{id}`), never empty. Somebody new comes onto it only with a keeper's commit
or restart; taken off by an `act` as well, of a keeper, an admin or the owner. Whoever is on it goes by an `act` of their own
whose list lacks them and is otherwise as it was, the last keeper too; the last person cannot, and the channel
is deleted instead. Whoever is on it may ask
for it (`acl_get`), since somebody on it may not be in the group yet. Such an `act` may have 8192 bytes, since a hundred people do not fit 4096.

A channel is made by `channel_create` with `"enc":2`, `id` and `state` (the SHA-256 of the group's public
state, `Founding::hash`) in the signed action, and the state itself beside it in the frame.

**What the server checks** is in the design, §9, by number; 1, 2, 3 (but the list), 4, 6, 7 and 8 are one
call, `Outside::take`, which changes nothing where it refuses. What is left is the server's own: whether who
is let in is on the list (3), why somebody is removed (5), and whether a commit that only renews keys is
due (9). A commit is at most 256 kB, which with its base64 is what one frame holds.

**What is sealed.** `content` is as in a conversation. `meta` is
`{"enc":2,"g":…,"ep":…,"k":"…"}`: generation, epoch and the name of its key, with `re` where it answers
something, and in an edit `og` and `oep`, the generation and epoch the message was written at. Nothing else
may stand there (`message::Outer::read`). What it mentions, and a bot's commands, are inside.

**What may leave a client.** `exit::may_leave` looks at each frame last of all: one that names an
encrypted channel goes only if its kind is on a list, and with content only sealed. Kinds nobody knew when
it was written do not go. `mls/tests/vectors/exit.json` holds every client to it.

**Held to the same.** `mls/tests/vectors/rules.json` has commits with whether each is allowed,
`machine.json` a device that comes back after a while, byte for byte. Both sides of
`client/src/lib/mls/mls.wasm` are checked with it; CI builds that file from its source and compares
(`mls/build.sh --check`).

**What the library does by itself.** OpenMLS seals and derives keys for many at once on the threads of
`rayon`, one for each processor, started with the first commit a program makes or takes and kept. In a
browser there are none. The server starts them with the first commit it is sent, and only under the
switch. Once the clients use it, they belong into what each says of its threads.

**How the server holds it.** A group lies in the database as its last commit left it, with who is in it and
who keeps it in rows beside it. No group is kept in memory. For a commit the server reads the group, has
OpenMLS take the commit on that copy, and then writes the new state, the commit, the welcome, the list that
came with it and the entry in the audit log in one transaction, which is on the disk before anybody is told
(`synchronous=FULL` for these alone): after a crash all of it is there or none. Should OpenMLS panic on what was
sent, the copy is gone, the request is refused (`mls_refused`) and nothing else happens (`guarded` in
`ws_mls.rs`). What a panic is not, a stack or a memory that runs out, still ends the process; the sizes that
are checked first are what stands against that.

Who is still to be taken out is worked out from the list, the devices and the group each time, and is not
noted anywhere, so a restart forgets nothing. Only whose turn it is, to join or to take somebody out, is in
memory (`rooms.rs`).

A channel begins for each person with the newest message there was when they came onto its list, also for
somebody who was in it before: nothing older is in their history, and no edit, reaction or deletion of it
is sent to them.

**Paths, and who they are for.** For whoever is on the list, by `App::allowed` with `Perm::View`: `history`,
`messages_get`, `reactions_get`, `read`, `notify_set`, `send`, `edit`, `eph`, `react`, `delete`, every live frame about
messages, every `mls_…` frame of the channel, and for moderators its entries in the audit log. For owner and admins as well, by
`App::sees`: the row in `ready`, `channel_deleted`, `acl_get`, `acl_set`, `channel_update`, `channel_delete`, and
the entries in the audit log. For nobody: `file_begin`, `files_list`, `table_join` (`encrypted`), `voice_join`. A connection that did
not say which device it is gets none of it, whoever it belongs to.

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
`set_role`); the server knows them and refuses them. A client sends them
only to a server whose features lack `act`, and only for these five things
(`act()` in the web client; `Handle::act_unsigned` in the Rust core, which
sends nothing for any other action); a server that has `act` is told by
`act` alone. One part of the server
is still changed without a signature: its picture and the sound slots
(owner, `set_icon`, `sound_slots`) and the soundboard (admin, `sound_add`,
`sound_update`, `sound_delete`). The server writes each such change to the
audit log in the same transaction, with no signature at all (`sig: null`,
the server's word alone), under whoever sent the frame and with no channel,
so admins see it and moderators do not; the kinds are `icon`,
`sound_slots`, `sound_add`, `sound_update` and `sound_delete`, none of them
an action a signed `act` can name. What changes nothing writes nothing.
Who keeps an encrypted channel is logged the same way (`mls_keepers`, with
who was added and removed), with its channel: what its maker signed is the commit.
The other entry without a signature is a claim link taking the server from
its owner. Apart from these, a connection alone, however it was come by, carries no
authority over the server: that takes the key (see Known gaps 10).

### Who may see what

Authority is a fixed ladder (owner, admin, moderator, member) and one rule: act
only on someone below you. Audience is per channel: for each thing one can do
there (view, send, react, speak, …) either the default applies or a list names
exactly who may, by person (`u:{id}`), by group (`g:{id}`) or by role and
everyone above it (`r:{role}`). While guest mode
is on, the default for `view` is members and up, and guests see what is
opened to them ([Guests](#guests)). A channel can be made with
its list of who may view it (`channel_create` with `view`), so that it is
never there for anyone else, not even between making and closing it. Lists only allow; there is no
deny. Owner and admins always may, because they could add themselves anyway —
a channel is private from other members, never from the people running the
server. The one exception is an [encrypted channel](#encrypted-channels-a-trial):
owner and admins see that it is there and who is in it, and read it only if
its list names them. One function decides every request, and frames that belong to a
channel go only to sessions whose user may view it. When what someone may see
changes, the server sends them `ready` again and the client rebuilds from it.

A direct message is a channel with exactly two members and an id derived from
the server's and their keys. It is the one place where owner and admins do not
get in: no frame carries its content to anyone else, and moderation tools do
not reach into it. What is written there is encrypted between the two where
both have a client that can, and lies in plain text on the server where one
has not; the head of the conversation says which
([Direct messages, encrypted](#direct-messages-encrypted)).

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

### Guests

Guest mode (feature `guests`; `server.guests` says whether it is on) is about who
has joined and was not yet vouched for: a *guest* is a member of the role
`member` on a server that has the mode on. With the mode off, the role
takes nothing away but cases. Why it is as it is, and what is still to
come, is in [design/guests.md](design/guests.md).

The owner switches it with a signed action, `{"k":"guests","on":true}`.
Switching it on can do two more things in the same transaction: `promote`
makes everyone who is a guest at that moment a `regular`, and `lobby`
makes a voice channel of that name that guests see. Both are refused with
`on: false`, and stating what holds is refused ("Nothing to change."). Everyone
is sent `server` and a new `ready`. On a new server the mode is on
and there is a lobby (`--guest-mode off` starts a server with neither); a
server from before the mode has it off until its owner decides.

What holds for a guest, whatever any list says otherwise:

- **They see a channel only if its own list for `view` names them**, as a
  person, through a group or with `r:member`. A channel without a list is
  for members and up, and the server's default list (channel `""`) lets no
  guest in. Every other channel is not there for them. `channel.guests` tells clients which
  channels are open to `r:member`, and `restricted` is not said of a
  channel that every `regular` sees.
- **They never attach, share a screen, ping everyone or manage messages.**
  Writing, reacting and speaking go by the channel's lists. What is left is
  in `can`, as for anyone.
- **A channel begins for them when they joined.** `users.join_seq` is the
  `seq` of the newest message at the moment they were let in, and what is
  not newer does not exist for them: not in `history`, `messages_get`
  (`gone`), as the target of a reply, a reaction or `reactions_get`, in
  `last_seq` and the count of mentions, nor as a download at `/f/`. A frame
  about such a message (`edited`, `deleted`, `reaction`, `file_changed`)
  is not sent to them. Their conversations are not cut off.
- **They answer, and do not approach.** `dm_open` of a conversation that
  does not exist, a poke to someone they have none with, and
  `presence_get` of anyone else are refused. One that somebody opened and
  wrote nothing in is to them not there: that it was opened is told to
  nobody, and they would be the first to write.
- **They hand out nothing.** No picture and no card (removing one is
  allowed), no files with ephemeral messages, no seat at a table, no
  invite; one they made earlier lets nobody in while they are a guest.
- `ready` lists for them only the groups they are in, no sounds of the
  soundboard and no `cases_group`. The member list is still whole (Known
  gaps 37).

What is refused for this reason and is no secret has the code `guest`; what
needs a permission they do not have is refused as for anyone without it
(`forbidden`), and what they may not see as what is not there. All
of it is decided at each request, so making someone a `regular` opens
everything at once, the older messages included: they are sent `ready`, and
a client then asks again for logs it held, since what it was told of their
beginning no longer holds.

### Bots

A bot is a member like any other: a key of its own, an invite, the same
rights, budgets and signatures. What sets it apart is that an admin said
so (feature `bot`): `act {"k":"bot","user","on"}`, about someone below
them, logged like every action. `bot: true` then stands in the member, in
`ready` and in every `member` frame, and with the name of one who left
(`members`). Nobody says it about themselves, and a bot nobody marked is
shown as a person: the server cannot tell. The word belongs to the key and
outlives leaving, so a bot does not shed it by joining again.

A bot has no picture of its own. Marking one takes its picture away, and
`set_avatar` with a picture is refused from then on, so that no bot passes
for a person. Both clients draw every bot as a robot, whatever else they
are told: as round as everyone, with square eyes that follow from its key
and an antenna, and "bot" next to the name.

A bot's message can offer commands: `cmds` in its `meta`, 1 to 8 different
strings, each a `/`, a letter or digit and at most 48 characters in all,
on one line, with nothing invisible and no white space but single spaces
(`limits.commands`, `limits.command`; `command_ok` in `proto/`, which
server and core take from there, `commandOk` in `client/src/lib/commands.ts`, with the same test list).
They are signed with the message. The server takes them from bots alone
and refuses the message otherwise; an edit by someone who is no bot any
more may keep the commands that are there and bring no others.

A client shows them as buttons under the message, in the look of the
line of formats: each shows what it types. **What is on the button is what
is said.** A press sends exactly that text as an ordinary message, signed
by whoever pressed, in the channel, for everyone there to see; there is no
other effect and nothing hidden in it. That is why a command is short,
readable and starts with a sign: a bot cannot have someone say words they
did not see. Buttons are shown only under a message that verified and
whose author is a bot now. They work in any client that does not know
them, too: the command can be typed. When a draft starts with `/`, the
commands offered by the messages loaded in the channel stand above the
composer where the formats do, the newest first, at most 12; choosing one
writes it and does not send it. The web client and the native one do all
of this alike.

A program that is a bot is built on the Rust core: `commands_meta` makes
the `meta` for `Session::say` (and nothing a server would refuse),
`State::is_bot` and `State::commands_of` say who is a bot and which
commands may be offered under a message, by the rules above. Its direct
messages are sealed and opened by the core like anyone's; a program that is
started again and again keeps `Pins` in a file, as the clients do
([The Rust core](#the-rust-core)).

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
stored. Version 17 brings `users.join_seq` (see [Guests](#guests)); for
people who were there already it is worked out from when they joined.
Version 18 brings `users.bot` (see [Bots](#bots)), version 19 when a file
goes by itself (`files.expires`), version 20 who stated that they can open
sealed messages (`users.dm_enc`, `dm_ts`, `dm_sig`), version 21 what finds a
member's files without reading each, and version 22 what is kept of
[encrypted channels](#encrypted-channels-a-trial) (the tables `mls_…`). The first trial servers
called the latter 21 as well; such a database is told by its tables, and refused.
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
pieces, the files a message carries, the bit rate of a screen share and of
a camera, the bytes, the side and the rate of a camera's stills, how many
screens and cameras one may watch at once, the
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
- Refusals: `tables_off`, `guest` (see [Guests](#guests)), `not_found` (a channel that is not there or one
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

**Cases** (features `cases`, `cases_switch` and `case_craft`). Members
earn cases by being in a voice channel, open them, and get an item; they
may wear one item on their card, and fuse ten of one tier into one of the
next.

```
client → case_open                   no fields; the server rolls
client → case_wear {id?}             an item of one's own, or none
client → case_drop {id}              throws an item of one's own away
client → case_craft {ids}            ten items of one's own, of one tier, into one of the next
client → act {"k":"cases","on"?,"group"?}        the owner: on or off, and who earns
client → act {"k":"case_gift","user","n"}        the owner: n cases to a member
server → case_opened {item}          to the connection that asked, and to no other
server → case_crafted {item}         likewise, what the ten were fused into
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
  wear and what to throw away. A new server has cases off: opening one
  is a game of chance, so a server has them only when its owner went
  looking for the switch (meta `cases` is `on`; nothing, or anything
  else, is off). A server from before this default that never had the
  switch touched has them off after the update too.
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
- **Fusing** (`case_craft`; the interface says "fuse", "verschmelzen").
  Exactly ten items (`limits.case_craft`, `cases::CRAFT`), each named
  once, all of the member's own, all of one tier and that not the
  highest, none of them worn, while cases are on, become one item of the
  next tier. The tier follows from theirs; seed and heat are drawn as for
  one out of a case, and nothing else in the request is read. All of it
  is one transaction (`Db::fuse_items`): the ten go and the one comes, or
  nothing happens. So the same request twice, or from two devices at the
  same moment, or two that share an item, never make two: the second
  finds an item that is not there. An item that is worn is refused
  (`worn`), not quietly taken off the card; someone else's, one that is
  not there and what is no id are refused in the same words (`not_found`)
  before anything is said of tiers; every refusal names the request
  (`ref: "case_craft"`). Like opening it is nobody else's business and
  not in the audit log. The one that asked is sent `case_crafted`, which
  changes nothing held; then the member's devices get **ten `cases`
  frames, one `drop` each, the last with the new item as `add`**. That is
  what a frame could say before there was fusing, so a client from
  before it, on a second device, ends up with the right shelf, and so
  does the core's `Shelf`. The feature is listed while cases are off too:
  a client then says why it cannot be done, rather than not offer it.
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
  came out of a case or was fused; `drop`, the id of one thrown away or
  given to be fused; `gained`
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
what one wears, opening a case and fusing items are a member's own matters like the
avatar and the name, which are not signed either; and an item is the
server's word from the start (it rolled it), so no signature of a member
could vouch for it.

### Identity files

An identity leaves a client as a file (`schatter-<first 8 of its key>.schatter-identity`,
JSON, 4 KiB at most), which every client reads and writes alike: `core/src/idfile.rs`
for the native client and Android, `client/src/lib/idfile.ts` for the web client and the
desktop app. `core/tests/identity-files.json` holds both to the same bytes: files each has
to open and to write again byte for byte, and files each has to refuse for the same reason.
What a file is, is told by what is in it and never by its name.

**Version 1** is the key as it is: `{"type":"schatter-identity","v":1,"secret","name"}`, the
seed as 64 lowercase hex digits. Whoever has the file is that person.

**Version 2** has the seed in a box:

```json
{"type":"schatter-identity","v":2,"name":"Mo","pub":"<64 hex>",
 "kdf":{"alg":"argon2id","m":65536,"t":3,"p":1,"salt":"<32 hex>"},
 "nonce":"<48 hex>","box":"<96 hex>"}
```

- `box` is XChaCha20-Poly1305 over the 32 bytes of the seed, with a random nonce of 24 bytes.
- Its key, 32 bytes, is Argon2id (version 1.3) over the password in UTF-8 after NFKC, with a
  random salt of 16 bytes. A new file costs 64 MiB, three passes, one lane: a tenth of a second
  in Rust, 0.9 to 1 s in Chromium here, where it is JavaScript.
- Everything beside the box is bound to it as associated data, in one form of its own and not
  as the JSON happens to be written. It is these lines, joined by a line feed, in UTF-8:
  `schatter-identity-v2`, `argon2id`, `m`, `t`, `p` (decimal), `salt`, `pub` (empty where the file
  has none), `name`. The name is last and nothing before it can hold a line feed, so no two files
  give the same bytes. A file with any of it changed does not open.
- `pub` says whose file it is before it is opened. Once open, it has to be the key's own.
- A password has 8 to 256 characters after NFKC, counted as code points. A longer one is refused
  and never cut: cut on the way in, it would open nothing on another client.

A file is input from anywhere. What it says of its cost is held to 19 to 256 MiB, 2 to 10
passes and 1 to 4 lanes before anything is worked out. That is what keeps a file from taking a
program's memory. The core also reserves it first and says so where there is none, but Linux and
Android promise memory they do not have and end a program that uses it, so little can be made of
that. The work is done beside the window: in a worker of the page, which leaving the dialog
ends, or on a thread, which works to its end. In the core one is worked out at a time, however
many are opened and left, so together they take the memory of one. A wrong
password and a changed file cannot be told apart, and the words say so much and no more. There
is no way back from a forgotten password, which the dialog says before one is chosen. A
password is never logged or kept, and wiped after use where the language lets a program do that:
in Rust, not in a page or in Kotlin. A version this client does not know is said to be later.

**Sealed with a keyring.** The desktop programs do not leave the key on the disk as it is where the
system has a keyring. The native client's own files are version 2 with
`"kdf":{"alg":"keyring","service","entry"}`: the box's key is a random one that the keyring keeps
as `entry`, and the associated data has the lines `keyring`, `service`, `entry` in place of the five
of Argon2id. Such a file opens on the computer it was made on and nowhere else, and every other client
says so. The desktop app seals with Electron's `safeStorage` and keeps the result in the page's
storage ([Desktop shell](#desktop-shell)). Android seals with its Keystore as before.

What that protects is a disk, a backup, a folder that is synced or copied. It does not protect
from a program that runs as the same person: that one can ask the keyring as Schatter does.
And it makes the keyring part of who one is, so the rule before all others is that nobody loses
their identity to it. The second is that nobody has to enter a password to use Schatter, that of
the keyring included:

- By itself a program seals only with a keyring that asks for nothing. The plain key goes when what
  was sealed opened without a question to the person, and the keyring was not found locked at a
  start since the computer was started: opened for something else meanwhile, it does not count.
  "Seal it now" does it on the person's word, and only then may the system ask them.
- A keyring may be locked later all the same (a login without a password, or one that was
  changed), and then the sealed key is not to be had without it. Whoever had to open the keyring
  at a start is offered once to switch the sealing off, and the settings offer it always. The choice
  is stored first. Then every identity here is stored as it is, and each seal goes only once the plain key
  was read back; a start that ends in between goes on with it. Off, nothing is sealed and the
  keyring is not asked for, until "Seal it now" has sealed something: a question that was closed,
  or no keyring, leaves it off. The settings say what that means: whoever gets at
  the disk can be that person.
- The plain key goes only once what was sealed was opened again after everything a keyring may
  have had in its memory only was gone. On Linux that is a start of the program after the
  computer's own: the kernel's `boot_id` is written down beside what is sealed, and has to be
  another one. The program started again proves nothing, since the keyring still runs. Nor does
  another login: a login that is let linger keeps its services, the keyring among them, so the
  session's number may change while its memory does not. On Windows a later start of the program is
  enough, since DPAPI keeps nothing it could forget. Where `boot_id` cannot be read, the key stays
  as it is, and the settings say so.
- The desktop app keeps the plain key beside the sealed one until then, for every key that comes
  in: made new, imported or put aside. The native client has one key for all its files, so it
  tries that one: at first it seals an identity that is nobody's (`identity.keyring.json`), and only
  once that has passed seals one's own. From then on a new or imported identity is sealed at
  once, with a key known to be kept. Until then the settings say that the key still lies there as
  it is. What an earlier version sealed for good stays sealed.
- A seal that opens is not given up for a new one either. Where the system wants a key sealed
  anew, the desktop app keeps the old one beside it until the new one has passed in the same way.
- Another identity takes the place of the one in use only once that one is put aside and the new
  one is stored. Without room for both nothing changes, the picture included, and it is said. A
  browser that lets nothing be stored at all takes it for the session, and says that. One that
  does not read stays where it is until there is room to put it aside: until then whoever one
  is instead is not stored.
- A sealed key that does not open is never written over and nobody new is made in its place. The
  window says which it is: locked, not answering (after 3 seconds; the system may be asking the
  person meanwhile, which is waited for), no keyring, or one without the key. It tries again when
  asked, takes an exported file, or starts as someone new after a question. Either way the
  sealed one is put aside as it is.
- Someone else in their place does not get the picture of the one who did not open. Worn by both,
  it would tell every server that they are one person.
- Without a keyring all stays as it was before there was one. The settings say which it is, that an
  exported file is the only way back, and offer to seal where that may work now. Only then may the
  system ask the person something for it.

### Desktop app download

The operator puts `Schatter-<n.n.n>.AppImage` and `Schatter-<n.n.n>-setup.exe`
into `{data_dir}/desktop/`. At start the server lists the highest version
(numeric compare; symlinks and directories are ignored) and hashes the files.
`/api/info` then carries `desktop: {version, linux?, windows?}` with
`{url, sha256, size, sig?}` per package, and `features` gains `desktop`.
`sig` is what `<package>.sig` beside it holds, if that is 128 hex digits: the
server passes it on and does not know the key. The info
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
downloads (of `desktop` and of `native`, to choose from) only from the server whose page it was loaded from, the app's notice
("Version x of the app is available from <host>") names the host of the
server that offers the version (never the name the server gives itself), and the app never downloads or installs by itself:
only when the user presses "Update" in that notice (or in the settings) does it load the
package, and it asks again before it restarts into it. Nor does it take the server's word for
what the package is: each one is signed with the release key (Ed25519), whose public half is
in the app (`RELEASE_KEY` in `desktop/update.js`), over the lines `schatter-desktop-v1`, file
name, version, size and SHA-256 joined by line breaks. The name says for which system it is, and the
version that an old package is not a new one. An offer that is not signed so is not shown at
all (`offerSigned`), and refused if the page asks for it all the same. An app built without a
release key takes no update from anyone; the release workflow does not build one.
The private half is kept by the maintainer (`desktop/sign.mjs`, README). What a server says about its package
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
that the package is the one the release key signed. Where the app says that an update failed
it gives no link to the package, which may be the wrong one. In a browser, and by the link of a
copy that cannot replace itself, a package is loaded with nothing to check it (known gap 18).
The native client does the same with `native` (`native/src/offer.rs`,
`update.rs`), from the same source (the info each server it is on hands
it, at the handshake and in `server` frames: nothing is asked of anyone
else, and nothing on a timer), and checks at least as much. Its packages
are signed with the same release key, over the same lines but the first,
which is `schatter-native-v1`, so that no signature of one app's package
is one of the other's. An offer without that signature is none: it is not
shown, not even as a link. What is offered has to be under HTTPS, at the
server's own host, the path exactly `/desktop/<this system's package of
that version>` (`schatter-native-<v>-x86_64.AppImage`,
`schatter-native-<v>-windows-x86_64-setup.exe`), a release above its own
version (never back, never a pre-release), 64 hex digits, 1 byte to
1 GiB. On Update the package is streamed into a file made new for it,
never held whole (`http::get_to` in the core: no redirect, the program's
one `User-Agent` and nothing of the person's, an end at 30 seconds of
silence, at 30 minutes and at the first byte beyond the size named); a
file whose size or SHA-256 differs is removed. On Restart, once more: the
size and the SHA-256; that it is an AppImage (ELF, marked `AI` 2) or a
Windows program (`MZ`); and on Linux the version the new program says it
is (`--version`, within 20 seconds, 256 bytes read), which has to be the
one offered: the signature names a version, and this looks whether the
program is of it. An AppImage (`$APPIMAGE`) in a folder the program may write
to is renamed over the running one (taking the new version's name if the
old one still had its release name) and started. A copy the installer put
in place (its `uninstall.exe` beside it) loads into its own folder
(`update/`) and runs the installer with `/S --updated`, which waits until
the program has ended (30 seconds at most), replaces it and starts it.
Anything else (a build of one's own, a copy unpacked by hand) cannot
replace itself, and the link opens in the browser, as before. A `desktop` field
with a foreign or malformed `url`, or a version that is not `n.n.n`, is
ignored. The Windows installer is unsigned until there is a certificate.

### Desktop shell

`desktop/` is an Electron shell around the same client build. It serves the
files from `app://schatter/` (with the server's CSP) and runs the page with
`nodeIntegration` off, `contextIsolation` on and the sandbox on. The page's
only way out is `window.schatterDesktop`: `version`, `setVoiceState`,
`setUnread`, `setBackground`, `setKeys`, `setWords`, `notify`, `flash`, `onKey`, `onOpen`,
`gpuEncoding`, `setGpuEncoding` and `allowCamera`, the key to talk (`talkWay`, `setTalkKey`, `onTalk`), the share's sound and title below, and for the app updating
itself `canUpdate`, `offerSigned`, `update`, `restartToUpdate`, `onUpdateProgress` (`desktop/preload.js`).
Main takes a message only from the main frame of its window at `app://schatter`, and
treats every argument as untrusted: states and keys are checked against fixed sets, text is
cut short, and only `app://schatter` gets the microphone, screen capture,
notification, full screen and clipboard-write permissions. The camera is not
among them: a request that names video is refused, unless the page has just
said that the camera is about to be turned on (`allowCamera`), which the
preload passes on only while the page has a press of the person to show for
it (`navigator.userActivation`). Main then lets one request for video alone
through, within ten seconds; one that names the microphone as well is refused
like any other. So nothing in the page opens the camera while nobody touches
the window. Other links open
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

**The key in the system's keyring** (`desktop/keyring.js`,
`client/src/lib/keyring.svelte.ts`; the rules are under
[Identity files](#identity-files)). The page holds the identity and keeps it
in its storage; main seals the secret with Electron's `safeStorage` and hands
it back. Three things decide how. On Linux without a keyring `safeStorage`
seals all the same, with a password that is in Chromium's source: what it made
then starts with `v10` instead of `v11` and is refused, whatever it says of
being available. It asks the keyring once a run and stays with what it got, so
main asks the Secret Service first, over `desktop/dbus.js`, whether there is a
default collection and whether it is open: one that is not there yet is not
asked, and one that is locked is asked only for a key that is needed or when the
person pressed for it. On KDE `safeStorage` does not use the Secret Service but
KWallet itself (`org.kde.kwalletd5` and `6`), whatever the Secret Service says:
measured with Electron 44 on a bus that was listened to, and named by
`getSelectedStorageBackend`. Whether KWallet would ask the person cannot be told
beforehand, so there the app seals only on "Seal it now". What was asked for once and refused can only be asked
again by a new start, which "Try again" makes. And its calls wait for a person
without an end, so each has one here. A new key is therefore stored plain and
sealed at first, with the run of the computer it was sealed in (`keyringSince`); a
start in a later one opens the sealed key before the app is loaded, and drops the plain one. Chromium only adds to the file its storage is in, so what
was written over could still be read there months later. What takes the place of a
plain key therefore says so in its own entry (`renew`), which needs no room the
key did not have, and once no plain key is left the page hands all of its storage to main, which keeps it in `storage.json`,
empties the storage (that makes a new file), and the page writes it again. Only
then does the mark go; where anything of it failed, every start tries again, and
the settings do not say "sealed" before. That is only done before the app is loaded,
when nothing else writes to the storage. The storage may be full at any point of this:
then what was there stays, the start goes on, and the settings say that the sealed key
found no room. The copy goes when a later start has found
everything in its place, and makes good a start that ended in between: with what is
missing, never over what is there. A copy that is there and cannot be read this time is
not taken for none: nothing is written back or made anew then, and a start that finds
nobody without it ends and says so. An answer
of the keyring that comes after another identity took the place counts for nothing.

**The key to talk while another program is in front** (`desktop/talk.js`;
the native client does the same, `native/src/elsewhere.rs`). It is off until
it is switched on, and the key is looked at, not taken: the program in front
goes on getting it, so nothing is grabbed and nothing hooks the keyboard. On
X11 and on Windows main asks every 12 ms whether that one key is down
(`XQueryKeymap`, `GetAsyncKeyState`). X11 answers with all keys at once, and
the one bit is read; what other keys do is not looked at, nothing is written
down, and nothing of it leaves the machine but the sound. It runs only with
push to talk, in a call, while the window is not in front. Which key it is
follows its place (`KeyboardEvent.code`), on Windows through the layout of
the program in front, whose numbers move with the letters. Under Wayland no
program may ask what a key does. There the desktop's GlobalShortcuts portal
is asked to say when the key goes down and up, for as long as a call lasts;
the desktop asks the person, chooses the key (the settings show which it
took) and keeps it from every other program meanwhile. A desktop without the
portal has no way, and the settings say so in place of a switch that does
nothing.

The microphone must not stay open because something here fails. Whatever
ends the listening lets go of the key: the window in front, the call over,
another key or way of talking, the screen locked, the page reloaded, the
portal or the bus gone, an answer that does not come. A key found down counts
only once it was seen up, so one held through any of these has to be pressed
anew. While the key is held main says so every quarter of a second, and the
page shuts the microphone once it has not heard that for a second.

What main calls the system with is koffi (MIT), the app's only package that
ships: a foreign function interface with its binaries ready made, so nothing
is compiled at a release. Its `koffi.node` lies beside the asar
(`app.asar.unpacked`), where the integrity check does not reach (Known gaps
31). D-Bus is spoken by `desktop/dbus.js`, some two hundred lines of our own:
the packages for it bring a dozen others into the process that may do
everything. Everyone who is logged in can write to that connection; a message
is held to 1 MiB, to its own lengths and to 16 levels before it is read, one
that is wrong ends the connection, and only the owner of the portal's name is
heard on the key, for this session and this shortcut.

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

What a shared window is called goes to the page the same way (`shareTitle`). Main picks the
source for the page's own request (a request from any other frame gets no source at all), and
keeps the name of what was picked only if it is a window and the session is not Wayland: a
screen is "Screen 1", and the portal's word for a stream is no title (on Wayland the page is
not given `shareTitle` at all). The name is cut to 128
characters and handed to the page once, when it asks; it is then forgotten, as it is when the
next request for a screen begins. The page asks after every pick, also when the setting or the
server says no title is sent, so that nothing stays behind. A window is named by whatever
program or web page owns it, so the page treats the name as a stranger's text and makes a
title of it (see [Screen sharing](#screen-sharing)); the server checks it again.

### Voice

Voice channels are rooms you are either in or not; there is no call to start.
The client opens one WebRTC connection per voice session: its Opus microphone
track up, one track down per other participant. Signalling rides the same
WebSocket (`voice_join` → `voice_answer`, then server-initiated
`voice_offer` / `voice_sdp` whenever participants come and go).

A client may give its join a name (feature `call`): `voice_join {channel,
sdp, call}`, 16 to 40 letters and digits, made up anew for each. The server
says it back as `call` in the `voice_answer`, every `voice_offer`, the
`voice_closed` and the `error` that refuses the join, to that session alone.
Someone who goes from channel to channel, or whose call is made anew, has two
of them on one connection for a moment, and what the server still says of
the first is not about the second: the client passes over what bears another
name. `ready` carries `call` as well, the name of the call the member is in
on whichever connection. A server without the feature says none of this.
There the core and what is built on it still tell an answer by the line of
the microphone it names (the client makes that name up, and passes over at
most 64 answers that name another), and a browser cannot, since it calls
that line `0` every time (Known gaps).

**Joining again without being asked.** A client joins again when the
connection to the server comes back, and once or a few times when only the
voice connection broke. That turns a microphone on, so it has two bounds, the
same in every client:

- Two minutes after the call was last known to be up, by the clock on the
  wall, it is over, and the client says so. The clocks that programs wait by
  stand still while a computer sleeps, so a laptop closed in a call would
  otherwise go on talking the next morning. Awake again, the old connection
  still looks up for a moment: a client that has not looked at the clock for
  longer than 75 seconds does not take that for a sign of life (`core/src/lifeline.rs`,
  `client/src/lib/lifeline.ts`).
- Where `ready` says that the member is in a call on another device, that one
  keeps it: `call` is none of the names this client gave. Its own old call,
  which the server holds until it notices the loss, is one of them. So the
  last eight names are kept over every join, those by hand too: whoever
  changes the channel while the way is gone and nobody knows yet has left a
  call the server never heard the end of. A server without the feature is
  taken by its word on the channel: in one this client was in since the last
  join that was answered, the client joins, as before; in another one it is
  another device. Joining by hand takes the call over either way (`moved`),
  also where the join could not be sent before the connection was back
  (`OwnCalls`, in both files).

Nor is a call made anew that someone ended while that was under way
(`kicked`, `moved` and what else is somebody's decision): it bears the name of
the call that broke, and counts for the one that is to follow it, as long as
the person has not joined another since.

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
answer is a string of at most 512 KiB (`frames.ts`, as the core), the screen and camera slots of an
offer are short strings, and a remote voice, screen or camera stream is kept only
for a member of that server, at most 64 of each. A microphone that goes away
mid-call is fetched again and the person told, and the chosen one is taken
up again when it is plugged in again (`devicechange`, only while a
microphone runs); a microphone or capture fetched and not taken into the
call is stopped. Where the browser has `setSinkId`, everything the client
plays goes to the speakers chosen in the settings; speakers that are gone
play on the default, without an error and without asking again until they
are listed again.

A voice channel is written in as well (feature `voice_text`): it is a text
channel that can also be joined. Everything a text channel takes it takes
too, by the same checks and from the same budgets: messages with their
edits, deletions and reactions, ephemeral messages, files and the file
browser, what was read, mentions and the notification setting. Who may is
the channel's own lists (`send`, `react`, `attach`, `mention_everyone`,
`manage_messages`) next to `speak` and `share`; being in the call is not
asked, so someone can read along and answer without joining. Only a voice
channel can be joined (`voice_join` names no text channel), and deleting
one takes its messages and files along. In both clients a click of the
mouse on the row of a voice channel opens what is written there and the
second of a double click joins; a key, a finger or a pen joins at once.
The row says what is unread, as a text channel's does. On a server that
does not list the feature neither client offers or counts a voice
channel's messages, and the web client sends nothing about them.

The row of a channel, text or voice, has no buttons, so that its name has
the whole width. What is done with a channel is in its menu (right click,
the Menu key or Shift+F10, a finger held on the row): what is written in a
voice channel, mark as read, copy the name, files, settings, delete. The
web client times a held finger itself (`held` in `lib/actions.ts`) where
the browser makes no `contextmenu` of it, as Safari on an iPhone.

Two things silence someone in a channel, and `voice_state` says which:
`listen_only`, when the channel does not let them speak, and `gagged`, when a
moderator muted them. They are told apart because a moderator can lift only
the second. Either way the server passes on nothing that person sends, a
screen and a camera included: `screen_start` and `camera_start` are refused,
and a share or a camera that is running ends.
A moderator's mute is kept in the database (`users.voice_muted`), like a
timeout: it outlasts leaving voice, a restart and leaving the server. A
member's own mute (`voice_state` with `muted`) is held to as well: their
microphone is not passed on, while a share of theirs still is. Whoever
becomes the owner is freed of a moderator's mute and of a timeout: nobody
would be above them to lift it.

Moving to another voice channel is a leave for those who see only the old
one; joining the same channel again as one was, or starting a running share
again, tells nobody. Leaving the server ends voice at once (`voice_closed` with
`left`). A `voice_sdp` that answers no offer the server is waiting on, and
a `screen_watch` or `watch` of someone in the same channel who shows nothing,
change nothing and get no reply (rule 5); a client must not wait for one.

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
- **In a window of its own.** Either client takes a watched screen out into
  a window, one for each, and leaves it out of its own; closing the window
  puts it back, and it closes with the watch. Nothing of it reaches the
  server. The web client draws the same tile into an empty page
  (`lib/apart.svelte.ts`, `window.open` of `about:blank`, which has the
  page's origin and its content security policy); the picture there is
  silent and the page plays the sound, since a browser starts no sound in a
  window nobody pressed in. The desktop app opens such a window by its name
  alone and no other, and grants it full screen and nothing else. The
  native client's window (`ui/apart.rs`) has a state of its own and no
  call: the program's window hands it what stands over the picture, and
  does what is pressed in it. Its frames, not the program window's, pace
  the pictures made for it (`stage.rs`).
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
  Whoever looks away from a camera and back has their track
  kept, and gets a new keyframe for it from the ration of those who are moved to
  another size.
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
- **What it is called.** A share may have a title (feature `screen_title`):
  a short line its sharer gives it, which the sharer's `voice_state`
  carries as `title` to everyone who sees the channel, whether they watch
  or not. `screen_start` may bring one, and `screen_title { title }`
  changes it while the share runs; an empty one, or none, takes it away.
  The server takes a title of at most 64 characters (and of at most 256
  bytes as it comes, before anything of it is read), trimmed, with no control character in it, no
  line or paragraph separator and no direction override or isolate
  (U+202A to U+202E, U+2066 to U+2069, the ones that make a line read
  other than it was written), and with something to read: one made of
  blanks and characters that show nothing is refused. Joiners and
  direction marks are part of writing and stay. The rule is
  `proto::screen_title_ok`, so that server and core cannot differ. Only
  the sharer sets it, and only while sharing: the request names no one,
  the server looks up whose session asks and whether they share, at every
  request, and holds it to what `screen_start` is held to (the `share` and
  `speak` permissions, nobody silenced). A title is gone with its share: on
  `screen_stop`, on leaving the call or the server, when the connection
  ends and when the share is taken away. A share started again while it
  runs keeps the title it has, and what that `screen_start` brings is not
  looked at beyond its form. It is kept in memory only: not in the
  database, not in the audit log, not in the server's own log.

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
uplink. A viewer on a weak downlink gets a smaller picture, and nobody else
does ([Several sizes](#several-sizes-of-one-picture)).

Where a title comes from: the desktop app offers the title of the window
that was picked, read once when the share starts; it does not follow the
window afterwards. A whole screen has no title, a share from a browser has
none (a page is not told what it captures), and under Wayland the app
offers none either, nor the setting for it, because what the portal hands
over is not a window's title. The title is text all the way: the client makes a window's name fit
the rule before it is sent (what a title may not hold becomes a space, what
is too long is cut and ends in `…`), the server holds it to the rule, and
whoever shows it sets it into the sentence "{name} is showing: {title}"
as letters, never as markup, set apart from the words around it (U+2068,
U+2069, which no title can hold) so that one written from right to left
moves nothing. It stands on the tile of the share and under the name in
the channel's list, cut where there is no room, whole on hover.

A window's title can say more than was meant ("bank statement – Firefox"),
and the server reads it like everything that is not end-to-end encrypted.
So the sharer is shown the title for as long as the share runs, in the
small picture of their own share, with a field to change it and a button
to take it away, and a line that says who reads it; a change reaches
everyone at once. And the desktop app has a setting, "send the window's
title when sharing", on at first: off, a share starts with no title, and
one can still be typed.

Why through the server rather than peer-to-peer: the sharer uploads once
regardless of audience, nobody's IP address is exposed to other members, and
it works through the one UDP port that is already open. The price is server
bandwidth and that the server could see the stream until end-to-end
encryption exists. A direct mode for small audiences is **planned**.

### Cameras

A camera (feature `camera`) is a second video track of the same kind, which
one may have on beside a screen. It has no sound: that is the microphone's
track. It is forwarded, budgeted and answered with keyframe requests like a
screen, in a slot of its own (`voice_offer` with `camera: { video }`), and
its codec is chosen by those who watch it (`camera_codecs`).

- **Nobody gets a moving picture unasked.** Whose camera is on stands in
  `voice_state` (`camera`). Everyone in the call sees a still of them, and a
  press on it asks for the picture itself (`watch { user, kind: "camera",
  on }`); a second press goes back to the still. `watch` with `kind:
  "screen"` does what `screen_watch` does, which every server knows and the
  clients go on using.
- **Stills.** Every half minute the client makes one of what the camera
  shows and sends it as `camera_snap { data }`: a JPEG of at most 320 points
  a side and 32 KiB (`limits.still`, `still_side`), base64. The server
  checks its length, its first bytes and the size its header names
  (`schatter_proto::still_ok`, which the core uses too), never decodes it,
  keeps the last one of each camera in memory only, and passes it on to the
  others in the call. Who joins gets those there are. One that is the last
  one again is told nobody. There is no frame that says a still is gone:
  `voice_state` without `camera` says so, and with it the server and every
  client let go of it. So with `camera_stop`, leaving the call, losing the
  connection or being silenced, the still ends as well.
- **Being told first.** That stills go out whether anyone watches or not is
  said before the camera goes on: its button opens a question with the
  picture, which nobody else sees yet, the choice of camera, and that
  sentence. The question can be switched off in the settings, which say it
  too. There is no key for the camera, since a key turns on what one may not
  be looking at. A camera is never turned on by a client itself: not after
  joining, and not at the next start.
- **The end of the call is the end of the camera**, whoever ended it and
  why: left, thrown out, the channel deleted, the right taken away, another
  channel, another server. In each client one place decides it, which every
  end goes through (`release` in `voice.svelte.ts`, `camera_settles` in
  `native/src/net/camera.rs`), and it knows one exception: a connection of
  the call that broke while the server is there is made again at once, and
  into that same call the camera goes along. It waits 20 seconds for it at
  most, runs meanwhile, and says so: the button is red and turns it off. Is
  the way to the server itself gone, nobody knows for how long. Then the
  camera goes off, both clients say why, and it stays off once the call is
  back. A question that is open closes with its call, and with the window
  going out of sight (hidden to the tray, in a browser also another tab in
  front): a picture that only its owner looks at stops there, in the
  settings too. A camera that is on goes on, and so does a screen, and the
  tray says so behind how one is in voice.
- **Being seen.** While the camera is on its button is filled with red, the
  voice panel says so, and one's own picture stands on the stage, a mirror
  for oneself alone, with who is watching and a button to end it. The
  capture ends with the last use of it, so the lamp of the camera goes out.
- **Right and silence.** The right is `share`, the one for screens; a guest,
  someone timed out and someone a moderator muted cannot turn one on, and
  one that is on ends.
- **Bounds.** What is passed on of one camera is capped by
  `--camera-max-mbit` (2.5; `limits.camera_kbit`). A channel shows at most
  `--max-video-publishers` screens and cameras at a time, together (16; the
  one beyond is refused with `full`). One person watches at most nine,
  together (`limits.watched`), so that a connection made afresh always has
  room for all of them.
- **What stays from the last time.** The line of the watched camera stays in
  the viewer's connection while the camera is on, and sends nothing when it
  is not watched. Looking at the same people again and again adds no line.

On the stage everyone with a camera has a tile: under a watched screen in one
row that scrolls, and where no screen is watched the live ones take its place
in a grid (1, 2, 2 × 2, 3 × 2, 3 × 3; on a phone one above the other, from
five on two beside each other) with the stills below. Who has no camera on
has no tile; the voice stage and the list of the channel show them.

A camera is sent in up to three sizes, and each viewer gets the one their
tile has use for: see the next section.

### Several sizes of one picture

Whoever shares a screen or shows a camera can send it in several sizes at
once (simulcast, feature `simulcast`), and the server passes on one of them
to each viewer. Without the feature on either side all of it is as it was:
one encoding, for everyone.

**The words.** `l`, `m` and `h` are the small, the middle and the large
size; what they measure is the sender's to say.

- `screen_start` and `camera_start` take `layers`, the sizes this client can
  send: each once, `h` among them; a screen has no `m`. Only then does the
  slot in the offer ask for them (`a=simulcast:recv`): a browser takes such
  an offer as asked to, so a client that did not say so is never given one.
- `watch { user, kind, on, layer }`: the largest size this viewer has use
  for; without it that is `h`, as with `screen_watch`. Watching again in
  another size changes that and nothing else, costs from the budget for
  `watch`, and is told to nobody.
- `layers_wanted { kind, layers }`, to the sender alone: which sizes anyone
  looks at. The others need not be made. Told as a share or a camera begins
  and when it changes; a size nobody looks at any more is asked for ten
  seconds longer, and where nobody watches it is `h`, so that who comes next
  finds a picture.
- `layer_shown { user, kind, layer, layers }`, to the viewer alone: the size
  they are sent from here on, and those there are. Not told of a picture
  that comes in one, unless it came in several before (a share that starts
  again): then `h`, of `h` alone.
- `line { lost }`, to who watches something, alone: of a hundred packets the
  server sent them in the last second, how many were lost on the way. Said
  when it changes, once a second at most.

**Who gets which is the server's to say** (`server/src/layers.rs`,
`TrackOut::takes_layer`). The viewer names a wish; the engine takes, of the
sizes that arrive, the one they wished for, else the next larger, else the
next smaller. A size counts as missing once another of the same picture has
gone on without it for two seconds, so a sender whose line carries only the
small one is seen in that by everyone. A time in which nothing comes of any
counts for half a second at most: neither a screen on which nothing happens
nor a line that was gone for a moment says which size comes next. Who has
not been sent anything yet waits up to three seconds for the size they
wished for (who looks at a text large is not shown it small because that
came first), and 0.7 seconds where a larger one is there.

A change happens only where the other size begins a whole picture, which is
asked for; until it comes, the size they have goes on. Whether a packet
begins one is read from its first bytes (VP8's descriptor and frame header,
H.264's parameter set), with no decoder. From there on the packets go out as
one stream: the sequence numbers go on by one, the time by as much as
passed, and VP8's own picture number and `TL0PICIDX`, which are rewritten,
since a decoder that sees them jump waits for pictures that never were. (A
picture number may have 7 bits, which start over every few seconds; from the
first change on it goes out in 15, so that it can go on from any other.)

Whether a capture comes in sizes or as one without a name is said by its
first packet, and what comes the other way after it is dropped: where an
answer names no sizes the library takes both on one line, and packets of
either kind in turn would move every viewer with each.

**Bounds.** A viewer is moved once a second at most, and told so once a second
at most for each picture (three times at once, as where a share starts again);
what was held back is said when its time has come, and only the newest of it.
The whole pictures asked for to move them are rationed as their own requests are, with a longest
wait of eight seconds, since everyone else who watches pays for them. A size
has a budget of its own, a quarter (`l`) and a half (`m`) of what the
operator lets through of one picture and never less than 64 kB/s; all of
them together have the one budget they always had (`--screen-max-mbit`,
`--camera-max-mbit`), so senders make the large one smaller by what the
others take. A description that names more sizes than a connection full of
pictures has is refused by the server, and one that asks a client for more
than four on a line ends the call in the core, because the library sets a
stream up for each.

**What a viewer asks for** (`client/src/lib/layers.ts` and
`core/src/layers.rs`, by the same numbers): the size their tile has use for,
from its height in pixels of the screen (a camera: up to 200 `l`, up to 400
`m`; a screen: up to 360 `l`), or less when their line is short. That is
measured over the whole connection: 8 % of the packets lost, or 400 ms more
there and back than at best in the last minute or two, for a second and a
half, takes one step down; ten seconds with less than 2 % and 150 ms take one
up, and twice as long each time that was too early, up to four minutes.
Either has to hold for all of that time: a line that loses packets every other
second stays where it is.
Between two steps down lie four seconds. Which packets were lost the core
knows from the numbers every packet of a connection has; a browser keeps
those to itself and says only what is missing of each stream, which is also
what never reached the server. So the server says it (`line`), from what the
browser acknowledges. A picture that is small because of the line says so,
and so does one whose large size does not arrive from its sender, and one
that comes large although the small one was chosen or is all the line
carries.
A size the server refuses for the moment (`rate_limited`) is asked for again
after two seconds, and twice as long after each further refusal, up to thirty;
until then nobody is said to be at fault.
At the tile one can choose "always large", which the line has no say in, or
"always small". The choice is kept until the program or the page is closed.

**What is sent.** The web client and the desktop app: a camera in 180, 360
and all its lines (`l` 150, `m` 400 kbit/s), a screen in half its width and
height at 15 pictures a second at most and 500 kbit/s beside itself. Where
the operator lets little through, the small ones take a part of it (15 and
30 %, a screen's 30 %), so that all of them together stay within it. Chromium
makes each of several sizes in three layers of time unless told otherwise,
which took a screen of text from 1.1 to 2 Mbit/s; it is told otherwise
(`L1T1`). It also makes the large one smaller as it begins, on a guess of
what the line carries, and with several sizes at hand does not undo that for
half a minute and more; so the large one holds its size for the first
seconds, each time it begins. The native client sends two, `l` and `h`: the
small one by an encoder of its own on the processor, from the same look at
the screen, while someone looks at it, and no large one while nobody does.
The Android app sends no pictures, and asks for the size it draws.

**On a sender's line that is too short for several, the small ones make
way** (`uplink.ts`; `has_room` in the native client's `net/sizes.rs`).
Chromium serves the smallest first and leaves the large one out where less
than a least bitrate is left for it, so that one thumbnail somewhere would
take the sharp picture from everyone. So a small size is sent beside the
large one only where the estimate of the line leaves that enough (1.5 Mbit/s
for a screen of 1080 lines); below, whoever asked for it gets the large one,
as without sizes, and is told. Nothing makes way where nobody looks at the
large one. A screen on which nothing moves sends little, and what
sends little is estimated low: there it can take half a minute until a
small size is made.

What came of it, in numbers, is in
[design/everyday-completeness.md](design/everyday-completeness.md#105-as-built).

## The Rust core

`core/` is what a client needs below its interface, for a desktop app, a
bot or a command line: no window, no microphone, no codec.

- **Identity.** The key, made on the device, and the file every client
  exports and imports, with a password or without
  ([Identity files](#identity-files)), so one identity serves all of them.
  The copies of the secret, of a password and of what a key is made from
  are overwritten when done (`zeroize`), as far as that can be done; what
  `Identity::secret_hex` and `Identity::export` return is the caller's to
  wipe. Opening a file under a password takes as long as the file costs,
  up to some seconds: `Locked::open` is not for a thread that draws.
- **Session.** One connection to one server. It makes the server prove its
  key over a number the server could not know, refuses a server whose key
  is not the one that was at this address before (the caller keeps the id
  between visits), signs the login for this server at this address, signs
  what is sent, and checks every signature that comes back: a message or
  an entry of the audit log says whether its author signed it, a reaction
  nobody signed is dropped, a deletion says whether whoever is named
  deleted. The server's nonce is 64 lowercase hex digits, as a server
  makes it, or the handshake ends. A `server` frame that names another id
  is reported as forged, as a `ready` that does is, and ends the
  connection: a server that says so after it proved a key is not the one
  that was let in (`a_server_that_names_another_id_later_is_hung_up_on`); so is a
  `challenge` after the login that names another id, and one that names
  this server is unreadable (`a_challenge_after_the_login_is_not_believed`). An edit does not name
  its author; whoever keeps the messages checks it with the same functions
  (`State` does). The list of who reacted to a message (`reactions`) does
  not name its channel: the session remembers the channel of the last
  4096 messages it passed on verified and checks each entry against it,
  leaving out whoever did not sign; the list for a message it has not
  seen is dropped as unreadable.
- **Address.** Without HTTPS a server is connected to, and asked for a
  file, only on this computer or a network of one's own, as the desktop
  app does it (`privateHost` in `client/src/lib/address.ts`,
  `private_host` here): anywhere else whoever is on the way could read
  and change what is said, and the address is refused before a name is
  looked up. An address typed without a scheme is HTTPS unless it is one
  of those. A browser brings `2130706433` and `127.1` into the form
  `127.0.0.1` first; the core does not, and takes a name that ends in a
  number as one's own only when it is four plain decimal numbers. The
  native client shows the offer of a newer version by the same rule.
- **Voice.** The WebRTC connection (str0m, the library the server uses),
  as a state machine without a socket, and a task that runs it on one:
  microphone up, voices, watched screens and watched cameras down, as
  encoded frames, a screen and a camera up, each in the sizes the server
  asks for ([Several sizes](#several-sizes-of-one-picture); which to ask
  for of others is `layers.rs`).
  It measures what the way to the server carries (the engine's estimate
  from what the server acknowledges, transport-wide) and says so
  (`VoiceEvent::Estimate`), and once a second how the connection does
  (`Link`: round trip, loss both ways, bytes). `want_bitrate` says how
  much a share would send, and the engine looks for that much room with
  padding; a call with voice alone sends nothing for it (measured: the
  same bytes with and without). It starts at 1.5 Mbit/s and grows by
  what is sent: next to 540 kbit/s of pictures it found 5.5 Mbit/s in
  ten seconds, next to 40 kbit/s it stayed under one. The estimate is the server's word: a
  server can make a share worse with it than it had to be, and no more.
  It is passed on when it moved by a twentieth, ten times a second at
  most, whatever a server acknowledges, and is a number up to 100
  Mbit/s whatever the engine says; one that finds the queue full is
  dropped like sound.
  Only Opus, VP8 and H.264 are taken. A STUN request from an address the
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
   that is left out, one by one; the rest of its frame is read. What a
   screen share is called is held to the rule the server holds a sharer
   to (`proto::screen_title_ok`): a title that is too long, more than a
   line, turned around or padded, or that comes with someone who shares
   nothing, is taken out (`VoiceState::mend`), in `ready` and in
   `voice_state`, as is who watches a camera that is not on, and the state
   is passed on without it. A still has to be a JPEG of the size a camera's
   may have, by its own header. Only a
   server that describes itself larger than any server does (in
   `challenge`, `ready` or `server`) is not read at all, since a client
   keeps that description. The frames that are only passed on (files,
   invites, bans, access lists, the blocked, who read what, the pieces of
   ephemeral files and the rest, `Frame::bounded`) are unreadable if one of
   their ids or texts is larger than that, or a list of them has more than
   4096 entries (a server lists a thousand invites or bans, two thousand
   files), or an upload address is longer than 2 kB. A page of the audit
   log is held the same way (4096 entries, each id, actor and signature an
   id's length, each action 64 kB; a server sends 100 entries of at most
   4 kB), and so are an invite made and an action done (`acted`). What a server says in an error is quoted in a
   few hundred bytes (its code in 64, its message in 300), and what it
   refers to only if that is an id or a word of at most 64 letters,
   digits, `_` and `-`.
3. **Nothing waits for ever.** Connecting, each step of the handshake and
   every write have a time; a server that says nothing for 70 seconds (it
   pings every 25) is left. Leaving a call takes at most six seconds,
   whatever the call's task is waiting for: should it not end within
   three, it is stopped and the server is told from here. A call's answer
   to an offer waits for room in a connection the server does not read,
   the call does not: its media and signalling go on, and a second offer
   before the answer could be read ends it (`overrun`). An offer that comes
   before the server has answered the join is of the call before, on its way
   when that was left, and is passed over; a join that is not answered ends
   after 20 seconds all the same.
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
   is not its own, or whose id or other person is longer than an id (the
   id is a hash, which a server can make of megabytes), is not passed on, and a mark of its archive later than
   its newest message is taken as the newest (a server keeps it so; a
   later one would keep the conversation away whatever came into it).
   Where a page of the audit log says to
   go on from (`next`) is passed on only as a place a log has, a number
   above zero; whether it leads further back is for the program that asks
   to hold it to (the native client asks only ever further back than it
   asked last). An ephemeral message is passed on once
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
   Encrypted channels are tested with the real server (`core/tests/channels_server.rs`) and, where one has to
   be held back or cut off, with one in memory (`core/tests/channels.rs`).

- **Sealed conversations** (`dm`). A session does all of it, so that a
  program sees texts: what is written into a conversation goes out sealed
  as soon as the other person is known to be able to open it
  (`Handle::say`, `edit`, `ephemeral`; the files of an ephemeral message by
  way of `Handle::pack`), and what comes sealed is opened after its
  signature was checked, with how it came beside it (`Seal`: `Plain`,
  `Open`, `Shut`). One that does not open is passed on with an empty text.
  An `edited` frame does not name its author, so it carries what it opens as
  and as whose, and `State` takes that for a message of that author only.
  The statement of this identity is made by the session, once, and a refusal
  of it is not passed on. Whom nothing is written to in the clear any more
  is in `Pins`, people and conversations: one for a whole program, given to
  every session and kept by the program between its runs. It ends at 4096
  people a server and 1024 servers, and past that everyone there counts as
  remembered. It also knows whose each conversation is that a session was
  told of, for as long as the program runs: a `State` keeps one that nobody
  has written in over a lost connection, and the server does not list it. So
  whether something is a channel, someone's conversation or in doubt has one
  answer (`Vault::peer_of`), by which it is sealed, shown (`State::seals`)
  and taken from a server; in doubt nothing goes out
  (`Error::InDoubt`). `Handle::request` looks at what leaves once more, for
  whatever was made past `say`. A conversation beyond the 10 000 a client
  keeps is not passed on, since what was written into it would go out as into
  a channel.
- **Encrypted channels** (`enc`, `devices`). A program hands its sessions one `Devices`: what it calls
  itself, a folder of its own and, where the system keeps one for it, a key of 32 bytes. Without one the
  session says nothing of a device, and nothing goes into such a channel (`Error::NoDevice`). The session runs
  the machine of `mls/` and tells of it without MLS: `Frame::Encrypted`, which no server can send, and out of it
  `State::encrypted` (how a channel stands, who can read it with which devices, the code, who waits),
  `State::lines`, `State::missing` and `State::devices`.
  - **Writing** is `say`, `edit` and `ephemeral` as everywhere. What is written while the channel is not ready
    waits, 256 at most and for two minutes (`enc_late`), and goes out in its order; what the server calls stale is sealed and sent again under
    the same id at the next epoch. Only an echo with this person's own signature counts as sent. What cannot go
    out is heard as an `error` with its id and a `code` of the session's own (`enc_closed`, `enc_no_key`,
    `enc_invalid`), a press as `acted` or an `error` (`enc_not_now`, `enc_no_device` besides).
  - **Reading.** `Message::seal` is never `Plain` there: what came unsealed is `Shut`, and `Message::shut`
    says why. A message whose key is still to come is held back for up to 30 seconds and then shown as waiting
    (500 are kept). `State` closes one that stands after a message of a later epoch, whichever page came first.
  - **Who is called** is set in `Message::ping` after opening, and `@all` from somebody who is neither keeper nor
    moderator is taken out. For what is unread the session asks for pages by itself after connecting, one at a
    time, the newest 200 messages of a channel and 2000 in all. These answers are not passed on, and a page the
    program asks for in that channel meanwhile waits for them, ten seconds at most.
  - **The exit.** `Handle::request` refuses what may not leave (`Error::Unsealed`), and the task that writes to
    the connection looks at every frame once more, however it was made.
  - **The disk.** Each thing is a file, written beside the old one, synced and renamed over it, and only then is
    anything sent. If that fails nothing is sent, and the channels are `Broken` until the next connection begins
    again from the disk. Files are sealed with the program's key if it gave one, and those that were not are
    sealed when they are next opened. Unless a sealed file opens with the key it gave,
    nothing in the folder is touched (`Trouble::Locked`); one that does not read beside those that do is put aside as `.bad`, and a device that does not read begins
    anew with the keys it had. The folder has a lock: a second program gets `Trouble::InUse`.
  - **What ends a channel.** A signed `mls_gone` that is not from before this person came in closes it; its text
    keys go after 30 days, if the program connects to that server by then. One's own leaving or deleting
    removes all of it once the server has confirmed. Anything else that makes it go (a `ready` without it, a
    `channel_deleted`, the feature no longer listed, no answer to `mls_hello` in 30 seconds) is *missing*, and
    the keys stay. A server that is only taken off the list keeps its keys; `Devices::forget` is for an explicit wish.
  - **Work and threads.** A step that changes a group runs on tokio's blocking threads, one at a time for each
    session, and no frame is read meanwhile; 64 commits are taken from one answer, and the rest is asked for
    again. Besides, there are the threads of `rayon` (see "What the library does by itself").
  - **Nothing takes the place of a vanished encrypted channel by itself.** Where the open one goes away (deleted,
    taken out, left out of a `ready`, or only the connection is lost), a client shows that and why, and has no
    message field until the person picks a channel. Otherwise a server could choose the moment in which the next
    line goes into another channel in the clear, and the exit would not stop it: the frame is an honest one.
    So `State` keeps the channel over a lost connection and every `ready` until `mls_ready` has answered (or 30
    seconds went by), and afterwards `State::encrypted` still has it, as there, missing, or closed with how and
    by whom. Only one the person was never in is not there at all.
  - **Lines** ("Olivia let Mo in") are kept in the same folder, the newest 200 of a channel, and go with its keys.
    That somebody was taken out names nobody: the device that did it may have been asked to by the server.
  - **A device that was taken back** from another one says so at once (`no_device`, `ref` `mls_device`, as at each
    connection after it) and writes nothing more. `Devices::renew` lets go of the device's own file alone: the next
    session is a new device with the text keys, the lines and the rest. Whoever the person had not said yes to
    stays `Unproven` (`Machine::open`). The same holds where that file was damaged.
  - **A folder in two places** (a backup put back, a copied profile) makes two programs one device. The machine
    notices by a change its own key made elsewhere (`Event::Copied`). Then the session renews the device as above
    and ends, and the program connects again as after any lost connection. By itself it does so once in 24 hours
    for a server, noted in `more`, since a server that lies can bring it about. Within that time it answers
    `device_copied` (`ref` `mls_device`) at every connection, refuses what is written with the same code, and waits
    for its person. Nobody took it back, so it is not `no_device`.
  - **A list is signed** (letting in, taking out, leaving) as the server gives it at the press (`acl_get`), but
    for what the press is about, and not at all where it lacks somebody who is in the group.
- **State.** What a client knows about a server, built from `ready` and
  kept up by applying frames: members, channels, who is in voice, and a
  log of at most 2000 messages per channel, of at most 24 channels as the
  web client keeps them (`MAX_LOGS`: opening one, `State::use_log`, or a
  page of its history lets go of the log opened longest ago, a log that
  only messages made going first; a message for a channel without a log
  is kept only while there is room), each with at most 64 kinds of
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
  at most four interim answers are passed over before the answer.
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
  `case_opened` or `case_crafted` with an item that cannot be is
  unreadable; neither changes anything held. See [Cards and cases](#cards-and-cases).

Not in it: reconnecting, checking a file against its signed hash, and
everything that makes or plays media.
Those are the program's around it (see [The native client](#the-native-client)). A core that trusts the server's key in place of its
certificate needs the login bound to the TLS connection first; until then
it checks certificates as a browser does (see Known gaps), against the
usual authorities, the ones this computer trusts and whatever roots the
caller adds, and speaks TLS 1.3 only, as every Schatter server does. The
usual authorities come with the program (`webpki-roots`), so a computer
with an empty store connects all the same. The computer's own (a
company's, or one a person installed) are read from the system's store
with `rustls-native-certs`: once, on a thread of their own, at most 1024
certificates of at most 16 kB each. The first connections wait up to
three seconds for that and go on without if it takes longer; a store
that cannot be read, or an entry that is no certificate, is passed over
and fails no connection. How much of the store's files is read before
that count is taken is the library's to say: on Linux it reads the file
and the directory the system (or `SSL_CERT_FILE` and `SSL_CERT_DIR`)
names, whole. A root taken out of the store while the program runs is
trusted until it ends.

## The native client

`native/` is Schatter as a desktop program without a browser inside: a
window on the core, drawn with Rune (github.com/anomalyco/rune, held to
one commit), in the web client's design and with its features. It is a
workspace of its own, because the window needs system libraries and exact
versions the server does not (`native/README.md`). It runs on Linux
(X11 and Wayland) and is built for Windows.

Two of Rune's crates, `rune` and `rune-image`, are built from a copy in
`third_party/rune/` (Rune is MIT; its licence and notices are kept there)
at the same commit as the rest of Rune, with three changes to how it
draws the window where there is no graphics card (its CPU painter and
its X11 frames):
an opaque image drawn pixel for pixel goes into the frame a row at a
time instead of being shaded pixel by pixel; on X11 a frame goes to the
server through shared memory (MIT-SHM) where the server has it and the
connection passes descriptors, else through the socket as before; and a
picture that changed repaints only the tiles over the rows that changed,
which the atlas finds by comparing each row as it copies it, instead of
hashing every texel each frame. Watching a shared screen without a
graphics card took 84 to 88 % of a core before them and takes about a
third with them (`native/RUNE-CHANGES.md`, which also has a change
that was measured and dropped). A fourth change carried is a fix of a few
lines to Rune's own code: on Wayland a window drawn on the CPU that was
still moving after a frame asked for no next one, so a hover's fade
stopped after its first step until the window's clock woke it a second
later, and a row the pointer had left kept its toolbar meanwhile; it now
asks, as Rune's GPU frames do (`native/tests/hover.rs`, run by
`native/wayland.sh`, which found it). `native/Cargo.toml` takes the
copy with a `[patch]` of Rune's git URL, so `Cargo.lock` differs only in
the two entries having no source; `native/rune-tests.sh` runs Rune's own
tests of what was changed, in a checkout of Rune with the copy laid over
it. `third_party/rune/README.md` says how to carry the copy to a newer
commit, and that a fork of Rune, or Rune itself, is the better home.
resvg 0.45.1 is copied the same way into `third_party/resvg/`, changed to
draw the pictures out of cases as Chromium does
(`third_party/resvg/SCHATTER.md` lists each change; see Cases below).

```
  ui.rs, ui/  the window; a State per server, drawn       (the window's thread)
     ▲ Update            │ Cmd
     │                   ▼
  net.rs      Sessions, the Call, files, reconnecting      ("net": tokio, one thread)
     │  Opus frames ▲        │ H.264 frames ▲      │ HTTP
     ▼              │        ▼              │      ▼
  audio: Mixer → sound card  "decode" → stage → window   fetch: pictures, files, uploads
         sound card → gate → Opus   crates/share: "share": capture → H.264, "share-sound"
  desktop.rs: "notify", "notify-clicks", tray, "keys"   (Windows: toasts, Rune's tray; desktop/windows.rs)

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
- **Connecting is the web client's** (`net.rs`, `retry.rs`): a server that
  cannot be reached is tried after 1, 2, 4 … 30 seconds. After eight tries
  in a row the person is told, a call in it ends, and from then on it is
  tried every five minutes or so (a quarter more or less at random, so
  that an update of a server does not bring everyone back in the same
  moment) for as long as it is on the list, on the same timer as every
  connection and no thread of its own; one that kicked or banned someone is
  not tried again by itself. One that stays away is also tried when the
  window is looked at, once and not within 30 seconds of the last attempt,
  and, with the count started over, when the network comes back
  (`online.rs`: a route out that was gone is there again, looked at every
  two seconds, as the web client acts on the browser's `online`). What a failure says to the person is the web client's words
  for it. Where reading stopped, for a server without `read`, is kept in
  `read.json` (at most 64 servers of 2048 channels each, 4 MB). Names are
  checked before they are sent by the web client's rule and the server's
  limits (`names.rs`).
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
  ephemeral messages and the pieces of their transfers, joining and
  leaving a call or a table, what the call is told: mute, screen,
  watching; a game's moves) goes on a task of its own, at most 64 waiting
  for each server, past which it fails at once: one that stops reading
  holds up only what goes to it. What goes to one server goes in the
  order it was asked for, each task waiting for the one before it, so
  that a leaving that takes its time (the core gives it up to twice 3 s)
  still comes before the join asked after it. A joined call is handed
  back to this thread and taken only if it is still the one wanted, on
  the connection it was asked on; otherwise it is left. One join is under
  way on a server at a time. In the call itself the answer to a server's
  offer waits for room in the connection without holding up the media,
  and a server that offers again before that answer could be read ends
  the call. Media never crosses the window's thread, except the newest
  picture of a watched screen, which the window takes when it draws. The
  window is woken by itself once a second, while a game is open, and while
  the fire of a voice channel's stage burns (every 180 or 520 ms, only
  with the window in front and where the system does not ask for less
  motion), while a GIF that moves is in view (each frame's time, 20 ms
  at least, the same conditions), and while a picture out of a case whose
  foil or stars move is in view (every 100 ms, the same conditions; what
  moves is set into Rune's live values, and nothing is built again). The window folds as the web client's
  does, by its width: up to 1040 points the list of members is a panel
  over the window, up to 760 the rail and the sidebar are as well, with a
  veil over the rest, and a button in the channel's header opens it.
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
- **The key to talk** is read in the window, from what the window is told:
  a letter, an F-key, and (`App::modifier_keys`) Shift, Ctrl, Alt or Super
  on their own, one event for each press and release. Caps Lock is told by
  no event, so while it is the key and the window is in front it is asked
  of the system every 25 ms from the window's own thread (`capslock.rs`:
  one X11 connection kept for it, or `GetAsyncKeyState`; no thread, no
  queue, nothing a server can change). A Wayland desktop cannot be asked,
  and there Caps Lock cannot be chosen.
  **While another program is in front** (`elsewhere.rs`) it is as in the
  [desktop app](#desktop-shell), by the same rules: off until switched on,
  the key looked at every 12 ms and not taken, in a call and with the window
  not in front, or under Wayland asked of the desktop's portal for the
  call. The key is kept by what it types, so the layout in use says which
  one that is, and is read again when it changes: on X11 the keysyms of
  each key and the group of layouts switched to, on Windows
  `MapVirtualKeyEx` with the layout of the program in front. What it does
  goes to `net` and not by way of the window, which may be busy or not
  drawn; `net` shuts the microphone when a held key was not said to be held
  for a second.
- **Sound devices in a call** (`crates/audio`: `recover.rs` the rules,
  `Devices::tend` what does them, five times a second from `net`). The
  card's thread opens the microphone or the output again in place, each
  by itself, while everything around the stream stays: the same capture
  thread hands the next microphone's frames to the same gate, encoder and
  clock, and the same mixer is played, drained by the timer while no
  device asks. To the others a break in the microphone is a pause like
  any other (more than 200 ms without a frame moves the clock on by the
  time that passed, never back), and the call, its share and what is
  watched are not touched. So other devices chosen in the settings are
  taken in the call that runs, the side that changed alone. A device that
  is lost while in use (unplugged, its driver failed: the stream's error)
  is opened again at once, the chosen one if it is still there and opens,
  the system's default otherwise, and the person is told once, with what
  is used now. While nothing opens it is tried again after 1, 2, 4 s and
  so on, every 30 s at most, with nothing told again; a side that worked
  for 30 s starts over. On another device than the chosen one, the list
  of devices is looked at every five seconds, and the chosen one is gone
  back to when it is in it again: five times at most with the same
  waits if it does not open, then not before it was gone from the list
  or is chosen anew, as each try is a short break in what plays. One
  opening is under way at a time, on the card's thread; asked more often,
  it is done once more after. An error of a stream that is no longer the
  one in use says nothing. Devices opened while another card thread hung
  get theirs by the same waits once it answers. Outside a call nothing is
  looked after: a test of the microphone and a tone keep the devices they
  opened.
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
  and that is louder than the level it is set to (-70 to -10 dB); it stays open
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
- **Screens.** Video is H.264 (OpenH264) and VP8 (the `vp8-encoder`
  and `vp8-decoder` crates, Rust), both ways: the client offers both
  when it joins, so a browser's screen comes in whichever it is sent in.
  A share starts in H.264; when the server says that a viewer cannot
  show it (`screen_codecs`), the client keeps what every such viewer of
  the call can show, as the web client does (`codecKey`: VP8, or H.264
  by the first four hex digits of its profile and its packetization
  mode, here `42e0` and `1`), and goes on in the first of H.264 and VP8
  in it. Unlike the web client it does not start the share again: the
  share's thread makes a new encoder, which begins with a keyframe, on
  the same slots, and every picture is written with its own codec's
  payload type; its time runs on, so a browser takes the new codec as
  the next picture. With nothing left that it sends, that viewer cannot
  be helped, the others keep their picture, and the sharer is told once
  a share. VP8 is encoded on the processor only (the cards' encoders
  make H.264), under the same rules of size, pictures a second, bit
  rate, keyframes and the processor's time as H.264
  (`crates/video/src/vp8.rs`, `src/rate.rs`). A server without `codecs`
  never says that a viewer cannot show the share; there the share starts
  in the first codec of the server's offer for its slot that this client
  sends (the core reads it from the offer, `ScreenReady::first`), as a
  browser sends the first of the offer when the web client leaves the
  order to it. Up to nine screens and cameras, together, are watched at
  once, and a tenth is refused with a word why; each has a decoder thread of its own, counted for as long as it
  runs and gone with its track, so that screens which come and go start
  no more of them (what was still queued for a track that ended is
  dropped, not decoded); the thread holds an H.264 decoder and, from a
  screen's first VP8 frame, a VP8 one, and a screen that changes its
  codec starts that codec's decoder afresh and asks for a whole picture.
  Frames it cannot keep up
  with are dropped before it, and a frame that does not decode asks the
  sharer for a whole picture, once a second at most. So does a frame that
  was dropped or lost on the way, and the decoder is told of it with the
  next frame: until the whole picture comes, nothing is drawn, rather than
  pictures built on one that is not there. A decoder that is behind
  decodes the frames that wait without turning them into pixels, and draws
  the newest. Before OpenH264 sees
  a frame, its NAL units are checked and a stream that announces a picture
  larger than 4096 × 4096 is refused; before the VP8 decoder sees one,
  its header is read and a keyframe larger than that is refused, as is a
  frame above 4 MiB, and an interframe before a keyframe is not decoded.
  The VP8 decoder is safe Rust but for SSE2 and NEON kernels of its loop
  filter; it is run inside `catch_unwind` all the same, so that a fault of
  its own is a frame that does not decode. A VP8 decoder cannot tell
  that a frame before this one is missing, nor a frame cut in its last
  partition from a whole one (the format gives that partition no
  length), and would draw what follows on a picture that is not there.
  So the thread is told with each frame whether one was lost before it,
  by the packets' numbers or because the queue before the decoder was
  full; the VP8 decoder then takes nothing but a keyframe, which is asked
  for, as for every loss. Colours are read the way the stream
  says (a browser sends a screen in full range and BT.709; read otherwise,
  everything is darker). Each watched screen is one picture (`stage.rs`)
  that a decoder sets anew and Rune draws again by itself; the window is
  woken only when a screen comes, goes or changes its size. Every frame is
  decoded (the next builds on it), but a picture is made of it only when
  it will be seen, and only as large as it is drawn: straight from the
  decoder's planes to the window's RGBA in one pass (averaged where it is
  smaller), at the window's pixels the tile takes (which the tile says
  when it is laid out, never more than the screen's own size), into the
  buffer Rune gave back for the one before. Rune then draws it pixel for
  pixel, from the nearest texel. A picture is made only once the window
  has drawn a frame since the last one was set; those that come faster
  than the window shows them are dropped before any of that, and the one
  after its next frame is the newest. A screen in no view the window
  built (another channel's chat), or a window that says its frames are
  kept from the screen (covered, minimised), gets a picture once a second
  at most. So a decoder holds its decoder's pictures and two buffers of
  the drawn size at most, and nothing is queued for the window. Sharing is a crate of its own,
  `native/crates/share`, which knows nothing of Schatter: `net.rs` asks it
  for a share, tells it how to go on, and passes on what it hands over (an
  encoded picture is offered to the queue of 16 that `net` reads, and
  dropped when that is full; the crate itself queues nothing, and a failure
  names its own share, so that a late one of an old share ends no newer
  one). It captures the screen, a monitor or
  a window (X11; on Windows, see below; under Wayland what the desktop's
  portal hands over through PipeWire), at the size, rate and bit rate the
  settings give, the web client's table, as far as the connection carries
  them (`rate.rs`): the pictures get nine tenths of the core's estimate
  less a voice and the screen's sound, between 150 kbit/s and the
  settings' bit rate, and the encoder is told while it runs, without a
  new one and without a whole picture. Pictures and size are given up
  only by a share that is short of bits: one that sent seven tenths of
  what it may in the last second, or whose encoder left a picture out,
  until it has sent less than four tenths for three seconds. (A screen
  that stands still sends little, so its estimate is small on any line,
  and it would be taken for a narrow one.) Short of bits, *text and
  code* keeps its size and gives up pictures (all of them with half its
  bit rate or more, then 30, 15, 10, 5 a second), and *games and video*
  keeps its pictures and is held at the web client's floor
  (`client/src/lib/floor.ts`: two thirds of width and height, 30 a second
  at most) once it has had less than four tenths of its bit rate for
  1.5 s, not in its first five seconds; held,
  it gives up pictures, and it is let go after ten seconds with half its
  bit rate or more, 30 s after it was held at the earliest and twice as
  long each time it fell again (four minutes at most). A screen is watched
  for what happens on it now, so nothing of it is kept for later, in
  either kind: while the oldest packet of its pictures has waited more
  than 100 ms to go out (`Call::screen_behind`), the share makes no
  picture (`Taker::room`), and the next one shows the screen as it is
  then. Should pictures wait for half a second all the same, the core takes
  no more of them until those have gone, and asks for a whole one to go on
  from. What waits is str0m's queue, sent at the pace of the estimate; the
  core tells it the time after each packet without a timer in between,
  whose shortest wait would hold a share to some six megabits a second.
  The sound's time runs on through its pauses, as the pictures' does: a
  browser would hold the pictures back for a sound that lags. Who encodes is
  behind one interface (`crates/video/src/encode.rs`): OpenH264
  (`encoder.rs`), or the graphics card where the settings ask for it (off unless
  switched on, as in the desktop app; a share that runs follows the
  switch) and the card has proved itself (below). A look at the screen that
  shows what the last one showed is not encoded, but once a second, so that
  whoever watches knows the share is alive (a graphics card is handed three
  more after a change, as it may hand back each frame with a later picture);
  under one's own share such a
  look counts as a picture, since whoever watches has it, and what the
  processor needs is measured on the pictures that were encoded. (X11 says
  what was drawn since the last look, Damage, and only that is read,
  nothing where nothing was, and all of it once a second in case the server
  left something out; the portal hands over a picture when something was
  drawn, and so do Windows' two capture ways, also when what was drawn is
  covered, so theirs is compared with the picture before as it is copied,
  as what GDI reads is.) OpenH264 cuts a picture into as many slices as threads encode
  it (the cores there are, 4 at most, and none for less than 270 rows).
  *Text and code* it encodes as screen content, *games and video* as
  moving pictures, which takes some two thirds of the time and spends
  more bits; a share that runs and is changed from one to the other gets a
  new encoder. Of text and code every other picture is one no picture
  refers to (two temporal layers, still constrained baseline), which
  takes a quarter off the time a picture takes. The colours a screen has
  are turned into the encoder's, and a picture that arrives into the
  window's, in whole numbers, in vector code where the processor has AVX2
  (`simd.rs`), so every machine makes the same bytes of the same picture.
  What each step costs is measured by `cargo run --release -p
  schatter-video --example measure` (`scale` for a screen made smaller,
  `decode` for a screen watched, `probe` for what a machine can do at
  all; `docs/testing.md` keeps what they printed). On Linux the card is
  asked by VA-API, on Intel's and AMD's cards
  (`vaapi.rs`); on Windows Media Foundation (`mf.rs`, below). libva is not linked: it is opened
  when a share asks for the card (`libva.so.2`, `libva-drm.so.2`, on a
  render node, so neither X11 nor Wayland has a part in it), and without
  it, without a card, or with a driver that does not encode constrained
  baseline to a bit rate, the share is encoded in software and the log
  says why. The stream is the same whoever makes it: constrained
  baseline, the parameter sets in front of every keyframe, keyframes
  first and when asked and at no other time, BT.601 said in the stream.
  For VA-API the parameter sets and the slice headers are written here
  (`headers.rs`) and handed to the driver.
  A card's encoder is a driver, and what it hands back is trusted as little
  as what a server sends, on either system (`card.rs`, `foreign.rs`). It is
  made, called and let go on a thread of its own (`share-card`), which the
  share waits for only so long: 3 s for it to be made, 1 s for a picture,
  4 s for all of a trial.
  Before it encodes a size for the first time while the program runs, an
  encoder of it made for that alone is handed made-up pictures, and what
  this client's decoder shows of its frames has to be those pictures (no
  block of 16 by 16 more than 32 of 255 from what went in, on average);
  that holds up the first picture of a share, and of a new size, by the
  time it takes. Every frame after that is held to the stream before it
  goes out, and then decoded by this client's decoder: what it makes no
  picture of is not sent. The stream is Annex B, of parameter sets and
  slices alone (filler, delimiters and the like are left out), at most
  4 MiB a frame. The sequence parameter set has to be baseline, of frames,
  of the picture's macroblocks, with picture order type 0 or 2 and no more
  references than the level holds, and is not what goes out: it is written
  again in this client's words (constrained baseline, the lowest level from
  3.1 on that holds the size at 60 pictures a second, the cropping to the
  picture's size, BT.601 limited, no reordering), keeping what the slices
  are read with. The picture parameter set has to be constrained baseline
  (CAVLC, one slice group, no weighted prediction, no redundant pictures,
  nothing of the High profiles); the slices P or I (an IDR picture I only,
  frame number 0), from the top and in the order of their macroblocks, of
  one picture, and shown in the order they are coded; and the parameter
  sets are put in front of every keyframe, also where the driver wrote them
  once or said them only beforehand. A keyframe a driver makes unasked is
  passed on, but not VA-API's, whose slice header, written here, would then
  say another thing than the picture is. A card that fails any of this,
  hands back no frame for 5 pictures in a row (or for 2 s), no keyframe
  within 10 frames of being asked, or does not come back from a call, is
  left: OpenH264 goes on from that same picture, with a whole one, and the
  card is not asked again until the program is started anew, so that a
  share does not go to and fro; the sharer is told once, and again when
  they switch the card on again meanwhile. A card that has no encoder for
  such pictures did nothing wrong and is asked again with the next new
  encoder. Which encodes, and why a card does not, is in the log ("the
  screen is encoded on the graphics card", "on the processor: …", "the
  graphics card's encoder is left for the processor: …"). What this does
  not notice is a card that passed its trial and later shows a picture
  that is a valid stream and not the screen. For a share the card holds three surfaces of the
  picture's size, one buffer for the encoded picture and at most one
  image to fill a surface through; a picture's parameters are destroyed
  with it. On Windows the card's encoder is the first MFT (`IMFTransform`)
  `MFTEnumEx` lists as hardware for H.264 that takes the stream (four are
  tried at most), driven as Chromium drives it: output format, input
  format, settings (`ICodecAPI`: a mean bit rate, CBR, low latency, no
  B-frames, CAVLC, one reference, keyframes only when forced), then the
  stream; the bit rate is changed on the way, a keyframe forced through
  `CODECAPI_AVEncVideoForceKeyFrame`, and the frame rate follows from the
  times the pictures carry. Pictures go in in system memory, NV12 (I420
  where NV12 is not taken), at the size of whole macroblocks with the
  edges repeated. The MFT writes its own parameter sets, or says them only
  in its format (`MF_MT_MPEG_SEQUENCE_HEADER`). A keyframe that was asked
  for and does not come is asked for again with the next
  picture, six times at most. Its events (`METransformNeedInput`,
  `METransformHaveOutput`) are taken one at a time (`BeginGetEvent`, a
  channel that holds one), and the order of the calls is modelled
  outside Windows (`mft.rs`) and tested there against a stand-in MFT made
  of OpenH264 that lags, leaves pictures out, holds them, changes its
  format, writes its sets once, fails, falls silent or never returns. The
  MFT's events are waited for 0.7 s at most for a picture, so that a driver
  that falls silent ends in an error of its own and its thread with it. Once a second the
  share's thread says what it sent, and the voice panel shows it as the
  web client does (`1080p · 60 fps · 7.8 Mbit/s`, and on hover who
  encodes it, and whether the processor or the connection keeps it below
  what was asked). A
  viewer's request makes the next picture a whole one. A stream the desktop ends (its own "stop sharing",
  a closed window) ends the share; its last picture is not sent on. On
  Linux the screen's sound comes from a sink of its
  own that every other program is linked into (`pactl`, `pw-link`,
  `parec`, and `pw-dump`; of what a tool prints at most 64 MB is read,
  and it is waited for five seconds at most, on the sound's own thread),
  on Windows
  from WASAPI's process loopback, which leaves this program's own sound
  out (Windows 10 2004 and later; before, the loopback of the whole
  output device, as the desktop app has it, the call's voices included),
  made 48 kHz stereo and sent as stereo Opus.
  On Linux it need not be every program: the share menu lists the ones
  that play sound, as the desktop app's `shareSources` does (by the name
  each gave the sound system, else its file's; 32 at most, a name cut to
  80 characters and held to what is drawn), and what is ticked there is
  kept (`share_programs`, 32 names at most; none at all is "every
  program"). The names are compared with the names of what plays and
  never reach a command. The list is not read by the window's thread: it
  takes what was last known, once a second while the menu is open, and
  what is older than three seconds is asked again beside it.
  What a share is called (see [Screen sharing](#screen-sharing)) is shown
  where the share is: on its picture as "{name} is showing: {title}", and
  as a second line under the name in the channel's list, both cut to
  their place and whole on hover. It is the core's, held to the rule
  already, cut to 64 characters again before it is laid out, and set
  apart from the words around it as in the web client. This client gives
  its own shares no title yet (Known gaps 31).
- **Capture on Windows** (`native/crates/video/src/capture_windows.rs`)
  has three ways, tried best first: Windows.Graphics.Capture
  (`win_wgc.rs`, Windows 10 1903 and later: a monitor or a window alone,
  from the GPU, the pointer and the yellow border left to the
  compositor, the border asked away), DXGI desktop duplication
  (`win_dxgi.rs`, Windows 8 and later: monitors only, not one turned on
  its side, the pointer drawn here from the shape DXGI hands over), and
  GDI (the screen copied by the CPU). The whole screen of several
  monitors is one picture of them all, laid out as they stand. Each
  picture is copied once from the GPU into memory the CPU reads, and only
  the newest frame is taken: the frame pool holds two, and what the
  compositor makes beyond them is dropped there. All of it runs on the
  `share` thread, which asks without waiting (the first picture of a way
  is waited for at most a second); a screen that did not change gives
  its last picture again. A way that is lost (a display changed, sleep,
  a GPU reset, a prompt or the lock screen) is built again, given up for
  the next after three losses in ten seconds or when it cannot be built,
  and the best is tried again after 5 s, then ever later up to a
  minute; while none works the last picture is sent for at most 10 s,
  then the share ends with the reason. A window or monitor that is gone
  ends it at once. `SCHATTER_CAPTURE=wgc|dxgi|gdi` takes one way only.
  What is platform-independent in this (rows copied by their pitch, the
  layout, the pointer's three kinds of shape, when a way is built again)
  is in `pixels.rs` and tested on Linux; the process loopback's formats
  and samples in `native/crates/audio/src/pcm.rs`.
- **Messages** (`ui/markup.rs`) are read as the web client reads them. A
  message is parsed once for its id and text, not on every rebuild, and
  the parse is linear in the text; at most 100 formatted pieces a
  message, the rest plain text. The rows of the channel on screen are made
  from the log (`ui/chat.rs`), 2000 messages at most; the logs of 24
  channels are kept, and a channel opened again whose log went asks for
  its newest page again, as the web client does. A message that
  comes at the end of it makes its own row, and the first message's again
  where the oldest went for it; the rows between stay as they are. Every
  other change (an edit, a reaction, a page of history, a picture that
  arrived, a name) makes all of them anew, and so does a message once
  what was parsed is more than twice the rows, so that what was parsed of
  messages long gone has an end in a channel that never rests. An address ends at whitespace, at one of
  `` <>"'` `` or at a direction control, and only a host a URL parser
  takes makes it a link (the `url` crate, the parse the web client's
  `new URL` follows). A link is drawn isolated, left to right, and so is
  a mention's name; a host of other than ASCII is shown in Punycode as
  the browser goes to it; it opens with what a browser would write as
  `%xx` written so. Both clients read the texts of
  `client/scripts/markup.vectors.json` to the same tree. A long message, ephemeral or not, is
  cut until it is opened. A mention goes to whom was picked in the list
  of members; a name typed and not picked stays text.
- **The bell and the direct messages** are the web client's
  (`ui/inbox.rs`, `inbox.rs`). Behind the bell are mentions, direct
  messages, pokes and reactions to one's messages, of every server: made
  of frames every client gets, only of what its author signed, never of
  someone blocked, each for the identity that server is gone to by, and
  kept in `inbox.json`, which goes with the first identity (100 entries, one server's oldest giving way first when one
  server has the most). Whose a message is that someone reacted to is read
  from the log, or from the few words kept of one's own last 200 messages
  on each of 32 servers. The direct messages of every server are a view of
  their own beside the servers, with those put away (`dm_archive`, kept by
  the server) in a list of their own; a conversation counts as archived
  while nothing newer than the server's mark is in it. Messages to us in a
  conversation are counted as they come, since a server sends no count of
  them.
- **Drawing.** The window is built again when something that is drawn
  changed, and rests otherwise: no frame while nothing happens. The
  levels of the voices in a call come five times a second and are never
  twice the same; the window is built again only when who speaks changed.
  A message for a channel that is not on screen builds it again only if a
  mark changed with it (a channel became unread, a mention is counted,
  the conversations change their order), so a busy channel elsewhere
  costs no frames. An error from the server makes the rows anew only if
  it is about a message of one's own. How far a channel is read is told
  to the server once a second at most, the newest mark when the second
  is over: told for every message of a busy channel, the server refuses
  most of them (eight a second is what it takes of history and marks
  together), and each refusal came back as an error. With `--trace` the
  program says once a second how many frames it drew, how often it built
  the window and made the rows, and how long the last two took (`TRACE
  drawn`); `native/measure.sh` reads that, and measures memory and
  processor from the outside.
- **Memory that was freed** goes back to the system (Linux with glibc):
  a few seconds after the start, after a share or a call ended and after
  a channel was left, the window's thread asks the allocator to give its
  free pages back (`malloc_trim`, the one call into C the program makes
  itself; a few milliseconds). Unasked, glibc keeps what a thread freed
  for that thread: 35 MB after the start, 90 MB after two shares and more
  with every further one while others are in the call.
- **Pokes** are shown and sent as in the web client, only where the
  server lists them: 4 shown for a server, none from someone blocked, and
  one id rung for once while the program runs (of the last 200 that
  came).
- **Pictures and files** (`fetch.rs`, over the core's HTTP). At most four
  requests for pictures run and 256 wait, of which one server has at most
  two running and 64 waiting, so a slow server holds up only its own;
  the window asks for no more of a server's than its queue takes, and the
  rest when they are drawn next. A server's turn is for talking to it:
  the picture is decoded in the turn of all. A server that answers "too
  many" (a member's budget for downloads, `server/src/budget.rs`) is
  asked again a second later, eight times at most, its other requests
  waiting with it. A file named in a message is checked against the
  SHA-256 its author signed before it is shown or saved. A picture is
  decoded off the window's thread, no larger than 8192 pixels a side and
  256 MB each while decoding (with four at once, about 1.3 GB at worst),
  and made no larger than it is drawn: a thumbnail to its box of 400 ×
  300 points at the density the window draws at (its scale times the
  zoom, 1 to 4; made again when that grows), a face 160 pixels, a card
  640; only PNG, JPEG, GIF and WebP reach a decoder, whatever else the
  library could read. The window keeps 400 at most, the one drawn
  longest ago going first, and 256 MB of them: past that, whole pictures
  go first and are fetched again when opened, then the oldest
  thumbnails, which stay blank until the pictures kept take half of that
  again; avatars are not let go for room. The rows are made newest
  first, and count as drawn in that order: where not all fit, the oldest
  rows' go. While they are made, room is made only of pictures they did
  not ask for, and not of faces; where there is none, an older row's
  picture is not asked for, so that the next rows do not ask again for
  what went. Rows made again only to stand before rows that are kept (the
  oldest message, when new ones come) take their pictures as they are. A picture that did not come is
  asked for again after a minute, and the box in the chat and the viewer
  say it could not be read rather than that it is loading. The pictures
  of an ephemeral message are decoded from the bytes that came, in the
  same turns as those fetched (four at once with them, 256 waiting), only
  where the type its sender gave and its first bytes both say picture;
  they are kept as the others, and let go of, the viewer closed on them,
  when the message goes. The viewer (`ui/viewer.rs`, `Lightbox.svelte`)
  shows one picture over the window, the whole one fetched when it is
  opened and its thumbnail in its place until then, at most eight times
  its size; it steps through the pictures of one message (32 at most).
  Every number of its arithmetic that is not one (a size a sender gave,
  a wheel, a stage of no size) is held to a scale and place it can have;
  a size a sender gave is taken only up to 65536 a side, and only for
  the stand-in. A file's name is shown as it
  would be saved, with nothing in it that turns its ending around. A
  download is read up to the size its message names (2 GB at most), two
  at a time and 16 in all, held in memory until it is checked against
  its hash, then written beside its place and renamed into it.
  **Pictures of one's own.** One's picture and the one behind one's
  card, as they are kept, are decoded the same way (on the connections'
  thread's blocking pool, no larger than the profile draws them) and
  handed to the window once each time they change. A picture chosen for
  the card is read up to 32 MB, decoded within the same bounds (PNG,
  JPEG or GIF by its first bytes), cut and encoded there as the web
  client does it (`ui/card.rs`, `make_card`), one at a time: a second
  asked for while one is made is not started.
  **A card on a rest of the pointer** (`ui/card.rs`, `Rest`) is one
  state for the window, whatever the lists hold: whom the pointer rests
  on and when, when a card that passed by goes, and one wake of the
  window asked for at a time.
  **A GIF that moves** is kept as its frames only where it is shown in
  the viewer or as a picture of an ephemeral message (a thumbnail, a
  face and a card stand still): at most 200 frames and 96 MB of them,
  from a canvas of at most 2048 pixels a side, each frame (which a GIF
  sizes for itself, and the library makes at that size before it lays it
  on the canvas) no larger than the canvas may be and made no larger
  than 1024 a side, a frame asked to stay less than 20 ms staying 100;
  what has more is cut where it stops fitting and goes round from there,
  a larger canvas stands still at its first picture. They are decoded in
  the turn of any picture, kept with it (and counted in the 256 MB), and
  the window sets the next frame into the picture's one `Pixels` from its
  own wake (`Client::animate`, asked for once, like the clock's): for the
  picture in the viewer and at most eight of the list, only while the
  window is in front and the system does not ask for less motion. The
  window has no thread or queue for them.
  **A sound or a film in the chat** (`film/`, `ui/film.rs`) plays in its
  message with what a browser's controls offer: play and pause, the time,
  a bar to seek on, a volume and turning the sound off; a film is drawn at
  the web's size (as wide as it is, 420 points at most, in its shape),
  and large over the window, as the picture viewer shows a picture, with
  the window made full screen (and a window again when the view closes,
  unless it was full screen before). A film's controls show while the
  pointer moves over it and for 2.5 s after, and always while it is held
  or their menu of speeds is open: the `film` thread decides it as it
  plays and sets a live value. A file plays at a browser's speeds (0.25
  to 2); its sound keeps its pitch (`film/stretch.rs`: WSOLA, pieces of
  40 ms moved by up to 5 ms to fit, on the `film` thread, holding at most
  a packet and two pieces it was handed), and the pictures follow that
  sound's clock times the speed. Three files play at once, sounds or
  films (`film::Players`: a player, a thread and a track of the mixer
  each); a fourth goes on the player that started longest ago, which
  makes way, and at most three are on their way. At its end a file
  stays, held there, and plays again from the start. It is fetched
  whole and held to its signed hash (one request at a time and at most two
  under way, those given up on included), a sound (type audio) and a film
  (type video) each up to 64 MiB, the web's `CHECKED_MAX`, and handed
  over as its bytes. A type that says nothing (none,
  `application/octet-stream`, `application/ogg`: a system that does not
  know the ending) is made up for by the ending of the signed name, and a
  sound's ending wins over a film's type (`.m4a`, `.mka`), in both clients
  alike (`played_type` in `fetch.rs`, `playedType` in `files.ts`); any
  other type stays what it is, whatever the name.
  What its sender said chooses how it is played (a
  sound's pictures, if it has any, are not shown; a film whose pictures
  are not played is refused); the bytes have to be that. Each is played
  by a thread of its player, `film`, that lives while a
  file is loaded (playing, held, or at its end: ten minutes held and it
  lets go), and is started only once the one before it on that player
  has ended: three at most. It
  reads the container itself, once, into where every packet lies and
  when it plays, and decodes no more than is about to be played: a sound
  of 64 MiB is never held decoded. MP4 and QuickTime (`film/mp4.rs`: the
  `moov` box and its sample tables, an edit list's shift, the track's
  turn for a phone held upright, and the fragments of a file written in
  them, `moof` by `moof`, with the defaults of `trex` and `tfhd`;
  QuickTime's PCM, which counts every frame a sample, read by its chunks),
  Matroska and WebM (`film/mkv.rs`: the tracks and every block of every
  cluster, laced or not, sizes left unknown by a recording that never
  finished read as far as they belong), Ogg (`film/ogg.rs`: the first
  stream of Vorbis, Opus or FLAC; every page held to its CRC, one that
  fails left out with the packet it broke; the pages taken out in place,
  so that the packets lie one after another in the file's own bytes; a
  packet's time its page's granule position, spread over the packets the
  page ends), FLAC (`film/flac.rs`: a frame found by its header, which has
  to agree with the stream and its CRC-8, and ended where the next begins
  and either the CRC-16 comes out right or the next frame's number
  follows on), WAV (`film/wav.rs`: PCM of 8 to 32 bits and floats of 32
  or 64; a `data` chunk larger than the file reaches to its end) and MP3
  and ADTS (`film/mpa.rs`: behind ID3 tags, a stream taken up where two
  headers in a row agree, the encoder's Xing or Info frame left out).
  Every box, element, page and chunk is held to the one around it and to
  the file, every count to 2^19 samples a track before anything is made
  by it, every sample to 4 MiB and to the file, every time to four hours
  (a longer one is refused), every side a container names to 4096, at
  most 2^20 boxes (a file of fragments has six for each picture), 2^24
  samples of fragments, 4 million elements, 2^22 pages and 4096 chunks
  looked at, 256 frames laced in a block, 256 KiB of a codec's private
  data or headers, 16 tracks or streams; PCM is cut into samples of a
  quarter of a second and 64 KiB at most. The pictures are H.264 by
  OpenH264, taken apart first as a screen's are (`crates/video/src/film.rs`:
  slices and parameter sets passed, a set that announces more than 4096 a
  side or more than 4096 × 2304 pixels, or fields, refused before the
  decoder sees it; B-frames come out in the order they are shown and take
  the earliest time handed in), VP8 by the screens' decoder held to the
  same 4096 × 2304, and VP9 by `fabric_vp9` (`crates/video/src/vp9.rs`):
  every frame of a packet, split as the decoder splits it, has its size
  read from its header and refused beyond those bounds before the
  decoder, which takes up to 16 384 a side, allocates for it (a size taken
  from a reference frame was bounded when that frame was made); and AV1
  by `fabric_av1` (`crates/video/src/av1.rs`): every sequence header, in
  the `av1C` record and in every temporal unit (split into its OBUs as the
  decoder splits it), has the largest frame it allows read and refused
  beyond those bounds, or half the pixels for 4:4:4, before the decoder
  sees it (every frame is at most that size, or a reference frame's,
  bounded when it was made); a record of the professional profile (12
  bits, 4:2:2), which the decoder does not do, is refused with its name,
  and an empty one (ffmpeg writes it so in fragments) leaves the sequence
  header to the samples; 10 bits are made 8 and 4:4:4 made 4:2:0 to be
  shown. A panic of any of the three decoders is caught and is a picture
  that does not decode. What
  comes before a keyframe after a seek or a picture that did not decode
  is skipped, not failed. The sound is AAC-LC (HE-AAC as its LC core, at
  half its rate and without its highs), MP3, Vorbis and FLAC (symphonia),
  Opus of one or two channels (libopus) or PCM (here), made stereo at
  48 kHz, each packet at most 65 536 frames, a decoder's panic caught and
  the sound given up. What a decoder allocates by as it is made is read
  first: Vorbis' codebooks (symphonia makes a table of entries times
  dimensions for each, before reading it) are held to 2^20 entries and
  2^22 values in all, which also guards the soundboard's decoder; FLAC's
  block to 65 535 frames, one to eight channels; every sound to 8 to
  192 kHz. A film whose pictures are of another format (HEVC, …) is
  refused with its name and stays a file to download; one whose sound is
  of another format (AC-3, E-AC-3, ALAC, …) plays without it and says
  so. The thread decodes at most four pictures ahead, each made no larger than
  1920 a side, and half a second of sound ahead into the mixer's track
  for the file that plays (two seconds at most, with its own volume, held
  while paused, silent while deafened, played into no call); the pictures
  follow what of that track the sound card has played, and where nothing
  drains it for 250 ms, or there is no sound, the wall clock. The newest
  picture due is set into one `Pixels` that Rune draws wherever the film
  is shown; the time and the bars are Rune's live values, set from that
  thread, so that nothing of the chat is built again while a film plays,
  only when it starts, pauses, ends or fails. Seeking goes to the last
  keyframe before the place and decodes up to it without showing what lies
  before; held, the picture of the place is shown all the same. 48
  pictures or 64 packets of sound in a row that do not decode end the film
  or its sound with a word why. A decoder slower than the film (VP9 of
  1080p, AV1 of 720p) falls behind: once the next picture to decode is a second late,
  the film goes on from the last keyframe due, looked at twice a second
  at most.
  Uploads go two at a time and 64 at most, in pieces against a ticket
  the server hands out within 15 seconds; a ticket is taken once for each
  part, only from the server the upload goes to and only for its own
  path there, whatever host it names. An upload resumes where the server
  says it stopped, with at most every piece twice and 8 more sends; a
  photo loses where it was taken (JPEG APP1/APP13 but its orientation,
  PNG text, and what lies behind the picture: a phone's film of the
  moment, further pictures) if the setting says so (`strip.rs`, which the
  Android app takes too).
- **Cases** (`cases.rs`, `skin.rs`, `unbox.rs`, `ui/cases.rs`) are the web
  client's: the same words, odds, finishes and pictures, worked out from
  the same three numbers bit for bit (`skin.ts` checked against the web's
  own results in the tests). What a server says of cases is taken whole
  or not at all, as `applyCases` does, on top of the core's `Shelf`: a
  `case_opened` only while one is asked for, a refusal only by the error
  that names `case_open`, ten seconds of patience; and the same for
  items that are fused (`ui/fuse.rs`: `case_crafted`, `case_craft`). The
  crucible has places for as many as the server says it takes, two to
  twenty; another number is as if the server fused none. A picture is the web's
  SVG, the same to the byte, drawn by resvg (liquid metal painted
  directly), which is built from a copy in `third_party/resvg/` that takes
  its noise, blur, colours, gradients and edges from Chromium's drawing
  (`SCHATTER.md` there); what still differs is the edge of a shape. Tests
  hold the SVG to the web's own for 3600 looks, and every finish to
  pictures Chromium drew (`native/tests/skins`); `native/skins.mjs` asks
  both programs for as many seeds as one likes.
  It is drawn on a `skins` thread
  of its own: 32 waiting and 128 kept (600 × 192 pixels at most each,
  under 60 MB), the one drawn longest ago going first; what finds the
  queue full is asked for at a later drawing. The strip of an opening is
  thrown when a case is asked for (its tiles mean nothing), and its
  pictures are asked for then: every tile at a quarter of its size (75 ×
  26 at most) in the order they come by, then the last ten and what follows at
  their size, 68 pictures in all, within the same queue and what is kept.
  What a tier lays over a picture and moves (`ui/sheen.rs`: the gloss
  under the pointer, the foil that drifts and follows it, the stars of
  gold that twinkle) is Rune's live values, set by the pointer and by one
  tick of the window every 100 ms; at most eight pictures move at once,
  and none while the window is behind others or with less motion, when
  nothing wakes the window for them. Nothing in a picture comes
  from a server but a tier, a seed and a heat, each within its range, so
  none can be larger, slower or other than these. Only the rows of the
  shelf in view are built. The sound of an opening is made on an `unbox`
  thread, one at a time (an opening while one sounds is silent), and
  played as this side's own sound; another opening or the dialog closing
  silences it. The picture a member chose for their card is fetched as a
  face is, 640 pixels a side.
- **Sounds of the soundboard** (`sounds.rs`) are anyone's files: at most
  5 MB read and 30 s kept, decoded (symphonia; Opus by libopus) to mono at
  48 kHz inside a guard that turns a decoder's panic into "not a sound".
  A panic is all it catches: an allocation that fails aborts. So what a
  file says a decoder allocates by is checked first (at most 2^18 frames
  a packet), and a file is read for at most 2^18 packets and 2^26
  decoded samples. Symphonia's readers allocate by what a container
  says, too, before they read it; so before one sees a file, the sizes
  and counts of an MP4 or QuickTime file (every box within the one around
  it, every table's count within its box, every sample's size within
  the file), of a Matroska or WebM file
  (every element within its parent, laced frames within their block, a
  codec's own data 1 MiB) and of a WAV (every chunk but the sound within
  the file), the comments and pictures in a FLAC's metadata (each within
  its block), the frames of an ID3v2 tag (each within the tag) and the
  comments of an Ogg stream (Vorbis, Opus, FLAC), and the pictures in
  them, each within its packet, are held to the file
  (`sounds::sizes_hold`), from where
  symphonia would begin to read it: it looks for the first mark of a
  format it knows within a file's first MiB, whatever stands before it.
  What does not hold is "not a sound". The 16 played last are kept decoded.
- **The desktop** (`desktop.rs`). Notifications go over D-Bus from a
  thread of their own, at most 4 waiting; another thread listens for a
  click and knows the last 32. A tray (StatusNotifierItem) and keys that
  work in other programs (global-hotkey, on a thread of its own) ask the
  window for things through one channel; only the person and the local
  desktop write to it, never a server.
  **On Windows** (`desktop/windows.rs`) the same thread shows toasts
  (`Windows.UI.Notifications`) under an identity the program gives
  itself at its start (`de.schatter.native`, an `AppUserModelID`, with a
  name and the mark's picture under `HKCU\Software\Classes\AppUserModelId`,
  which the installer's uninstaller takes away), so that a toast shows
  "Schatter" and the mark as the desktop app's do; the last 32 are kept so
  that their click is heard, and one sends the same ask as on Linux. The
  words of a toast are a member's or a server's and are bounded
  (`toast.rs`: 200 and 400 characters, no control characters) and written
  into the toast's XML as text, every `&`, `<`, `>`, quote and apostrophe
  as an entity and every character XML does not allow left out, so that
  no message can add a picture, a button or a link to a toast; a test
  hands Windows' own XML parser such texts and counts what it finds. The
  tray is Rune's (`Shell_NotifyIcon` on a window of its own and a thread
  of its own), with the menu of the desktop app (`desktop::menu`, the
  same for both systems) and a click that shows or hides the window.
- **One program for one place.** Whatever is kept is kept in one
  directory, and one program runs on it, as the desktop app is one
  (`requestSingleInstanceLock`): a second start shows the window of the
  first, restored if it was put away, and ends before it has read or
  written a file there. This is Rune's `single_instance`, under a name
  made of the directory (`store::instance_id`: the first 8 bytes of the
  SHA-256 of its path as the system resolves it), so programs on
  different directories run side by side. On Linux the first holds a
  socket in `$XDG_RUNTIME_DIR` (`rune-instance-<name>.sock`, with a lock
  beside it), which only the user can reach; on Windows a named pipe of
  the user's session. A second start hands nothing over: `--address`,
  `--invite` and `--claim` given to it are dropped (Known gaps 32). A program that was killed
  leaves its socket and lock behind; the next start takes them over.
- **Closed to the tray.** Where there is a tray and the setting says
  so, closing the window hides it, as the desktop app hides its own (it
  was minimised before): a click on the tray's icon shows it or puts it
  away, the menu's first entry and a second start show it, and the first
  time in a run a notification says that the program keeps running
  there. Without a tray (no StatusNotifier host, or Windows' notification
  area refused it) closing ends the program, as before.
- **Asking to be looked at.** While the window is not in front, someone
  coming into one's call, a direct message and a poke mark it as asking
  for attention, and someone leaving or sharing a screen if that is
  switched on: the five switches of the web client's settings, with its
  rules (`attention.rs`, as `client/src/lib/attention.ts`): never while
  in front, never for a conversation set to notify about nothing, and
  the mark goes when the window is in front again. On X11 the mark is
  `_NET_WM_STATE_DEMANDS_ATTENTION`, asked of the window manager for
  the windows of this process (16 at most), on one thread that does
  what was asked last. Under Wayland the program asks the compositor
  for the window's attention (xdg-activation, as Rune does when a shown
  window is asked to take the focus: `AppHandle::focus`, which does not
  bring a window forward there) and the compositor shows it as it likes
  and takes it back when the window is in front; a window put away in the
  tray is not asked about. On Windows the taskbar button is flashed with
  `FlashWindowEx` (Rune's `WindowHandle::flash`, which the program has
  from `on_ready`): twice, left lit until the window is in front, and
  not while Windows holds notifications back (Known gaps 32).
- **Zoom.** Ctrl with `+` (or `=`), `-` and `0` draw what is in the
  window larger, smaller or as it is, in the desktop app's steps: half a
  level, a level being a fifth more, from -3 to 4. It is Rune's zoom of
  the view (`Cx::zoom`), kept in `settings.json` and held to those ends
  whatever the file says.
- **The settings a file brings** are held to their ranges whatever it
  says (`store::Prefs::sane`); a switch for attention that is not a
  switch is its default, and an accent is a hue on the circle and a
  strength from 0 to 0.3, worn by the rule of the web client's `theme.js`
  (`theme::own_accent`: a search of at most 240 steps, whatever the
  numbers).
- **The camera is the person's.** Slots for a camera that nobody asked for
  are handed back, and no camera is opened for them. It is opened for the
  question, for a look at it in the settings and for the call, by the person
  each time, and closed when the last of these ends; the call's end is an
  end, and a window that is hidden looks at nothing. Whether it may run is
  decided in `camera_settles` alone, which every change of what is wanted and
  every end of a call goes through; without a slot from the server it runs
  20 seconds at most. One camera is read at a time, and the next is opened
  once the one before is really closed, on its own thread (`Turn` in
  `crates/video/src/camera.rs`): a camera is one's at a time, and this
  program would tell itself that it is in use. It is read by the same machinery as a screen
  (`native/crates/share` with a target `camera:…`): on Linux through V4L2
  (`crates/video/src/camera_linux.rs`, YUYV and MJPEG, four buffers of the
  kernel's), on Windows through Media Foundation's source reader
  (`camera_windows.rs`). What a camera hands over is a machine's word, not a
  server's, but a USB plug can be anyone's: sizes are held to 4096 points a
  side, a picture to the bytes its form needs, and a JPEG is decoded by
  `zune-jpeg`, in safe Rust and held to the size it was agreed on.
  `SCHATTER_CAMERA=test` puts a drawn picture in the camera's place, for
  tests.
- **The stills of others** are read twice: their form by the core, then
  decoded once here (`still.rs`), at most one of a person a second, 64 kept, and only
  while their camera is on in this call.
- **The screen is the person's.** Slots for a screen share that the server
  offers without having been asked are handed back, and nothing is
  captured. One share runs at a time, and one the server ends is started
  again only by the person. A target that was chosen and is not there any
  more (a window closed or from an earlier run, a monitor unplugged)
  fails the share: the whole screen is never shown in its place, and
  Share or Ctrl+Shift+S ask to choose again. A window is the choice for
  the running program only, not kept. On X11 (and on Windows without
  Windows.Graphics.Capture) a window is read from the screen where it
  stands, so what lies over it is shared too; the share menu says so.
  On Windows with it the window itself is shared, as under Wayland,
  where the desktop's portal shares it. The person is asked once for each time they start a
  share, and not at all where the desktop remembers: the share asks to be
  remembered, and the token the desktop gives (`screencast-token`, one line
  of at most 128 printable characters, mode 600) is handed back at the
  next share; "Ask me which screen again" in the share menu lets it go.
  Stopping the share while the dialog is open ends the wait and closes the
  portal's session. Every wait has an end: 20 seconds for a portal that
  asks nobody, 5 minutes for the person, 10 for the first picture. The
  stream is read as shared memory only (the buffers asked for are
  `MemPtr` or `MemFd`, never DMA-BUFs), and never mapped by the stream:
  memory in a file (`MemFd`) is read from it with `pread`, as a mapping is
  only as good as its protection and size (PipeWire 1.6 maps
  `xdg-desktop-portal-wlr` 0.8's buffers with no access, as they are not
  marked readable, and reading them killed the program), and a read that
  comes short is a frame left out; memory within the buffers' block
  (`MemPtr`) is read where it is, PipeWire mapping that block readable
  and writable and its server holding each buffer to it. One picture is kept, in a buffer
  that is used again and not larger than 4096 rows of 4096 pixels and
  4 KiB of padding, and it is turned into colours only when the share looks
  at it. A stream that is paused with no format for 3 seconds (what a
  producer that is gone leaves), a stream in error and a broken connection
  end the share.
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
- **Coming back.** The voice channel is joined again with the connection,
  within the bounds every client has ([Voice](#voice)).
  A voice connection that worked and then broke, or that the server starts
  over (`renegotiate`), is made again, at most five times in a row with
  growing waits. One that the server refused (an `error` that refers to
  `voice_join`), closed on purpose (`moved`, `kicked`, `timed_out`,
  `no_access`, `channel_deleted`, said in the web client's words) or that
  never came up is not: that is someone's decision, or would fail the same
  way. A screen that was shared when its call ended, and is still wanted,
  is kept for the call that follows: its thread looks at nothing
  meanwhile, and goes on from a whole picture when the next call has its
  slots, so that under Wayland nobody is asked for the screen a second
  time. One share is kept at most, for 45 seconds, and not past leaving,
  stopping the share or choosing something else to show. After them the
  screen is wanted no more, which is said: a call that comes back in an hour
  does not find it shared. Meanwhile its button says that it is on, and ends
  it.
- **A share that runs is told.** Size, pictures a second, bit rate and
  kind (text or a game) are taken by the share's thread from the next
  picture on; another thing to show or the pointer switched makes a new
  look at the screen in the slots the share has; its sound is asked of the
  server again (`screen_stop`, then `screen_start`), since the slots are
  the server's. Which programs are heard is told to the links' thread
  alone, which looks again at once: the server is asked nothing, the
  pictures and their rate stay as they are, and the links of a program
  let go are cut.
  Choosing other sound devices leaves the call, and the share with it,
  as they are (see "Sound devices in a call").
- **Moving from the desktop app.** On the first start (no identity kept
  yet) the program looks for what the desktop app left
  (`~/.config/Schatter`, `%APPDATA%\Schatter`; `$SCHATTER_DESKTOP_DIR`
  for another place, and nowhere with `$SCHATTER_NATIVE_DIR` alone) and
  takes it over: the identity, the servers in their order with the keys
  each had on the first visit and the one looked at last, the settings
  that mean the same here, one's picture, and the conversations put away
  in the page before servers kept the archive, which are put away once
  with `dm_archive` on the first `ready` of their server that offers it,
  what is unread left out (`migrate.rs`, `archived.json`). The desktop
  app keeps them in the page's `localStorage` (origin `app://schatter`),
  which Chromium writes to `Local Storage/leveldb`. Where the desktop app
  sealed its key with the system's keyring, only that app opens it: the
  first start then says whose identity it is and that it moves as a file,
  and once that file was chosen there, the servers and the picture come
  along (`migrate::servers_after`). As long as nobody has a name here and
  no server is in the rail, every start says so again. The directory is
  read and never written (`leveldb.rs`): `CURRENT` names the manifest,
  which names the tables and from which log on the logs count; every
  record and block is checked against its CRC-32C, Snappy blocks unpack
  to no more than they say, every length is checked against what holds
  it, and the newest write of each key wins. A table's blocks lie in the
  order its index names them, each once, and unpack to four times what
  may be read at most, all tables together; the keys of a block, each
  made from the one before, to no more than the block may be. At most 64 MB a file,
  128 MB in all, read and kept, 256 files, 10 000 keys under the origin, 16 MB a value;
  a pipe or a device is not opened. A log cut short at its end (a crash
  of the desktop app's) is read as far as it is whole; anything else that
  does not read is an error, said in the window with the way by hand:
  export the identity there, import it here. Servers and the picture are
  taken only with the identity they belong to. Tested against folders
  Electron 44 wrote (`native/tests/electron`: one start, all in the log;
  two, the first's log a Snappy table, a key removed, keys changed), and
  against those damaged at random.
- **Guests.** On a server with [guest mode](#guests) on, a guest is told
  that they are one and what of the past they see, and is not offered what
  the server would refuse (sharing a screen, attaching files, a seat at a
  table, an invite, writing or poking first); without a text channel the
  lobby's chat is opened, and its voice never joined for them. Everyone
  else sees which channels guests are let into. The owner switches the mode
  in the server's settings, with the question the web client asks (make
  everyone there a member, make a lobby). Who sees a channel is one choice
  in words when it is made and in its settings, where people and groups can
  be picked as well; it is the channel's `view` list and nothing beside it.
- **The files of all channels** (feature `files_all`) stand first in the
  file browser of admins and the owner: one list, the newest first, with
  the channel of each file and a field that filters by name. A file that
  changes anywhere has it asked for again, one answer at a time.
- **Updating itself** and **the patch notes.** A newer release a server
  offers is loaded, checked and put in place on the person's word
  ([Desktop app download](#desktop-app-download)), with the web client's
  notices and words. Settings → About shows `CHANGELOG.md` as the web
  client does (`changelog.rs`, the same parse and ends), the newest
  release marked as this one; the first start after an update says the
  version and opens them. One line there says that the program holds
  software of others and where the file of their notices lies (beside the
  program on Windows, `share/doc/schatter-native` of its prefix on Linux,
  looked for once; where it is not found, as under `cargo run`, that the
  packages bring it).
- **What is kept.** `identity.json` (an [identity file](#identity-files),
  sealed with the system's keyring where there is one, and readable by
  its owner only on Unix; on Windows the profile's own permissions; one
  that cannot be read is moved as it is to `identity.unreadable.<ms>.json`,
  never over another, and a new identity is made, as the web client does,
  and said in a dialog), the first identity;
  `identities/`: the others, 16 at most, each in a folder named by the
  first 16 of its key with its own picture and card's picture (a folder
  whose file holds another key is left out);
  `server.json`: the servers in the rail (32 at most) and the key of
  every server that was reached (64 at most, each name cut to 64
  characters), under one spelling of its address, changed under one lock
  and never written larger than it can be read back (256 kB) — if that
  file cannot be read, no server is taken on trust and the person is told
  why; one torn by two writers or written too large by an older version
  is mended with its keys; which identity goes to each server of the rail
  (`who`, a key and nothing else, else the first); `settings.json`, held to its ranges when read;
  `voice.json`; `inbox.json` (written at most once a second, when it
  changed, and read up to 8 MB); `sealed-dms`, whom nothing is written to in
  the clear any more, by server and for all identities, which stays when a server is
  taken out of the rail; one's own sounds and picture. Every file is written
  through a temporary file of that write's own and renamed into place,
  and a server reached again with nothing changed is not written.

- **The keyring.** `keyring.rs` keeps one random key per installation: on
  Linux in the Secret Service (`keyring/linux.rs`, over zbus; the key
  travels encrypted, by the specification's
  `dh-ietf1024-sha256-aes128-cbc-pkcs7`, and plain only to a service
  without that), on Windows with DPAPI, which keeps nothing: there the
  `entry` in the file is the key, sealed for this user. `store/seal.rs`
  seals with it `identity.json`, those of `identities/` and the ones put
  aside (`identity.previous-…`), and holds the rules under
  [Identity files](#identity-files). A file that cannot be written does not
  keep the others open; those that still are, are counted in the
  settings. What an end in the middle of a write left beside an identity's
  file (`….tmp`) may hold a key as it is, and goes at the next start, if the
  file itself is there and reads. A collection is made only for a key that is
  to be kept, on the person's word, never to look for one. The session's own collection, which
  ends with the session, counts as no keyring. The keyring is asked on
  threads of its own; the window waits 3.5 seconds for it at the start and
  then shows what it waits for (`ui/identity.rs`), and nothing goes to a
  server until there is somebody to be (`net::ends`, `net::start`). One of
  `identities/` whose key is not found stays where it is, is counted in
  the settings, and its servers are gone to as the first, as with one that
  is damaged. A folder named by `$SCHATTER_NATIVE_DIR` is not sealed: it
  may be on a stick (`SCHATTER_KEYRING=on` seals there too, for the tests).
- **Identities.** One per server: the first start asks for a name (a
  new identity) or takes a file; adding a server asks which identity goes
  there, or makes a new one for it alone. The worker connects each server
  as its identity (`Conn::who`) and sends a name, a picture or a card's
  picture only to that identity's servers; another identity for a server
  is a new connection. The window's `me` for a server is the key the core
  held the server to (`ready.me`). Where that is someone else than before,
  the window keeps nothing of the one before (`Server::gone_to_as`), and
  the worker leaves the call, or the one still being joined, before it
  connects (`voice_ends_on`). An identity's file (`.schatter-identity`
  as this program writes it, JSON as the web client does) is told by what
  is in it, never by its name: dropped anywhere, picked as an attachment
  or for the file browser, it is held back and never sent, and offered to
  keep instead; opened with the program (a double click: the Linux
  packages' `MimeType` and `share/mime`, the Windows installer's
  `HKCU\Software\Classes`), it is offered too. A file is read up to 64 kB.

It holds to the rules of the core, with these ends of its own:

- **Threads:** the window's; `net` (tokio on that one thread); a `decode`
  thread per watched screen or camera (9 at most, counted until they have ended,
  also after their track did), which cuts a large picture into bands and
  turns them into pixels on itself and up to 3 threads that end with the
  picture; OpenH264 decodes on the `decode` thread alone (its own threads
  are not used);
  `share` while sharing, and another while the camera is on (in
  `native/crates/share`, as those of the next lines; on Windows one more
  beside it that reads the camera, and one for a moment to list them), which does the same the other way and has
  OpenH264's own threads under it (4 at most, one per slice; 2 more for
  the small picture beside a screen), and, where a
  graphics card encodes, `share-card`, on which the card's encoder is made,
  called and let go, with the driver's own threads under it (it ends when
  its encoder is let go, which nobody waits for; four at once at most, that
  of a trial and those still letting go of theirs counted, beyond which the
  processor encodes; one that does not come back from the driver stays, and
  the card is not asked again after that); with `share-links`
  and `share-sound` on Linux, `share-sound` on Windows, and `portal` and
  a single `portal` under Wayland (the portal's questions, the stream and the session's closing, in that order; on Windows, the system's own threads under
  Windows.Graphics.Capture and the process loopback, which call into
  this program only to set a flag or wake `share-sound`); on Linux `share-list` while the share menu
  asks which programs play sound, one at a time, and `share-dump` under
  it and under `share-links` for as long as one of the tools runs; while the sound card is open (a call, a test
  of the microphone, a tone or a game's sound),
  `schatter-audio-drain`, `schatter-audio-capture` when the microphone is
  taken, and `schatter-audio-card`, which holds the card's streams and
  opens them again, with the system's sound library's own threads under
  it (one card thread at a time: while one does not answer, at first or
  when it opens a device again, no other is started and the window says
  why); `schatter-audio-names` now and then for the list of devices,
  one at a time (and `schatter-audio-tone` in place of the card under
  `SCHATTER_AUDIO=tone`, for tests); `notify`, `notify-clicks` and
  `keys`, and the tray's (ksni; on Windows Rune's, and Windows' own for
  toasts); while the key to talk is listened for in other programs
  `talk-key`, with `talk-lock` beside it on Linux, which hears that the
  screen was locked, or `talk-beat` where the desktop's portal says what
  the key does (with one more of zbus' own for each connection), and
  `talk-way` for a moment to find out how it can be heard; `attention`, one at a time and gone
  once the window is marked; `rune-instance`, Rune's, which hears a
  second start; `schatter-roots`, the core's, once, for the system's
  certificates; `skins` once a picture out of a case is drawn, and
  `unbox` while the sound of an opening is made and played, one at a
  time; `updates` and `asks`, which hand the
  window what the connection and the desktop say; `game` while a game is
  open; `update` while an update is loaded or put in place (one at a
  time: the window starts no second while one is loading or loaded); `sweep`, once at a start, for a minute at most, when what an update
  left behind cannot be removed yet (on Windows, while the installer that
  started this copy is still running from it); `film` while a sound or a film of the chat is loaded, three at
  most, one for each player (a player starts a new one only once its one
  before has ended); and tokio's blocking pool, for decoding pictures and sounds,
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
  threads, 64 from the network tasks; 8 frames before each decoder; one
  picture to the `share-card` thread and one answer back, each waited for
  before the next, and one
  event of Media Foundation's at a time (Windows); 4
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
- **A film or a sound of the chat:** three at once, each as follows (some
  590 MB at worst each, 1.8 GB for three, as for four pictures decoding),
  with half a second of its sound stretched at a time and its stretch
  holding at most 69 000 frames handed in: its file (64 MiB at
  most) held while it is loaded, an Ogg's made smaller in place; the
  table of where its packets lie (2^19 a track, 24 bytes each, some
  12 MB at most a track); four decoded pictures ahead, each at most 1920
  a side (some 60 MB), the decoder's own pictures bounded by 4096 × 2304
  pixels a picture (OpenH264 some 230 MB at worst, `fabric_vp9`, which
  keeps 16 bits a sample and eight references, some 290 MB, `fabric_av1`,
  the same and the copies its loop filters make, some 450 MB, estimated
  from 97 MB measured for 1080p); two seconds
  of its sound in the mixer, and one packet decoded beside it.
- **Pictures and media:** 11 pictures that move on the stage (nine watched,
  one's own screen and camera) and 64 stills, 400 pictures and 256 MB
  of them in the window (an ephemeral message's among them), 128
  pictures out of cases and 32 waiting to be made (8 of them moving at
  once, with 21 live values each), 100 people on a voice
  channel's stage (6 in front of a screen, 8 columns of six around the
  fire; the rest counted), 48 layers of metal and lenses in a frame, 64 voices in the mixer, three
  files of the chat on tracks of 2 s each, 10 s of sound of its own and 16 of a
  game's sounds playing at once, 300 ms of
  what was played for the echo canceller, 1 s of a screen's sound waiting
  to be framed on Windows, and there 64 packets of at most 2 s taken from
  the process loopback at a time; beside a graphics card's encoder one
  decoder and one copy of the picture it is handed, and 32 sizes remembered
  as proven; a Media Foundation encoder holds 4
  pictures handed in and not given back (beyond, the oldest is taken to
  have been left out), 2 given back and not yet sent, one buffer for an
  encoded picture of 4 MiB at most where the MFT brings none, and 4 KiB
  of parameter sets it says beforehand. Capturing on Windows holds the picture
  it sends, the last of each way and one texture the CPU reads for each
  monitor (or the window); the compositor's pool two frames; a pointer's
  shape at most 512 × 512.
- The voice gate holds 30 ms of sound and a fixed state of a few kilobytes
  per call, starts no thread, and reads nothing from the server.
- **Ephemeral messages:** 32 transfers and 64 MB of files on their way in,
  128 MB of whole files and 200 messages a server in the window; a file
  that does not fit is said not to have arrived.
- **Games:** one at a time, at one table on one server at most.
- **Encrypted channels** (`src/ui/encrypted.rs`; the groups and their keys are the core's, see "The Rust
  core"). The program has one `Devices` in `channels/`, sealed with a key that is the secret of an identity
  that is nobody's (`channels/identity.json`, `Store::channels_key`): so it is sealed with the keyring and
  laid open with one's own, and neither can lose what could be read. The list behind the bell and what is
  remembered of one's own messages are written down without the words of such a channel.
  - **Nothing takes the place of an encrypted channel that went.** Whatever a server says, it stays the
    one that is open (`Server::settle_selected`), says that it is gone (`Server::left`) and has no line to
    write in, until the person picks another. The keys go nowhere with that line (`Client::line_went`),
    also where only the connection went: the window would hand them on to what follows it, and the Return
    of whoever types on would press that, a message's button or another channel's row. They come back with
    the line, in the same channel. `tests/encrypted.rs` types through a deletion, a removal and a server
    that is set back.
  - There is a line only where `Server::standing` says that what is written can go out; `submit` looks once
    more. History is asked for once the server has listed the channel on this connection.
  - **A keyring that is late or locked** costs nothing: the key is asked for when the connections begin,
    and where it is not given the core touches nothing (`Trouble::Locked`).
  - **Bounds:** 10 devices of one's own to be told of a server, 32 edits under
    way, 50 people offered to be let in at once. OpenMLS starts `rayon`'s threads, one for each processor,
    with the first commit, and a step that changes a group runs on one of tokio's blocking threads; none
    of it on the window's.

## The Android app

`android/` is Schatter for phones and tablets with Android 8 and later: the
screens in Kotlin (Jetpack Compose), everything that talks to a server in
Rust, on the same core as the native client. How its parts are laid out,
its rules and how it is built is in `android/README.md`; what matters for
the whole is here.

- **One door.** `android/rust` runs a connection per server and keeps the
  state (`core::State`). Kotlin sends commands and is told updates, both as
  JSON, through a handful of JNI functions; voice samples, the pictures of
  a watched screen or camera and the files of ephemeral messages have doors of their
  own. The core's frames can be written out for this
  (`core/src/wire.rs`): what was found out about a signature (`verified`)
  goes out with them and is never read from a server.
- **The server is trusted no further than elsewhere.** What the core
  checks holds here. On top of it the queue of updates is bounded, so a
  server that floods waits for the app, and numbers that Kotlin's types
  cannot hold are cut (`android/rust/tests/hostile.rs`).
- **What the web client has is read from it.** Words, themes, icons and
  emoji are taken from `client/src` when the app is built, and messages are
  parsed by `native/`'s parser, so that these cannot fall behind.
- **Sound** is recorded and played by Android, whose echo canceller and
  routing (loudspeaker, earpiece, headset, Bluetooth) it needs; gate, Opus,
  mixer and the call are the crates of `native/` and the core.
- **The identity** is sealed with a key in the Android Keystore that never
  leaves the phone, and is left out of backups. It is exported and imported
  as the same file as everywhere, with a password or without. What is to
  go into a file is held only until the system has asked where: an app that
  was ended meanwhile writes nothing and says so.
- **Encrypted channels** are kept in a folder that goes into no backup,
  sealed with a key the Keystore protects. Where that key is lost the phone
  is a new device; where the Keystore does not answer there are none for
  now, and it says so. What took a channel away leaves its place empty, also
  over the end of the app (`android/README.md`).
- **While the app is not in front** a call goes on by a foreground service.
  Messages reach a phone only while the app runs: there is no push server,
  since nothing here goes through a third party. Whoever wants to be
  notified all the time can have the app stay connected, which costs
  battery and shows a notification.
- **Not there:** games (an announcement says that they are played on a
  computer), sharing the phone's own screen or its camera (those of others
  are watched; why: `android/README.md`), tapping an invite link to open
  the app (a server's address is anyone's, and Android hands an app only
  links to addresses it was built for; links can be shared to the app,
  pasted or scanned).

## Roles

`owner` > `admin` > `mod` > `regular` > `member`, and one rule for all of
them: whoever acts on a person by their role acts only on someone below
them.

- A **member** is whoever joined: a guest, as the web client lists them,
  folded away at the end of its member list. While guest mode is on they
  see and do little until someone vouches for them: see
  [Guests](#guests).
- A **regular** ("Mitglied") is a member someone vouched for. The role
  gives no authority; it is what earns cases (see
  [Cards and cases](#cards-and-cases)) and what ends being a guest. The feature `regular` says that a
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
  their own. They can list the files of all channels at once (feature
  `files_all`: `files_list` with the channel `""`), the newest 2000 with
  `more` where there are older ones; nothing of a conversation or of a
  channel that is gone is in it, and a moderator is refused.
- The **owner** also renames the server, sets its picture, switches guest
  mode on and off, decides whether members may create invites and how many sounds of their own each role may
  keep, appoints admins, switches cases on and off, names the group that
  earns them (which decides nothing since the role `regular` does), gives
  cases away, and can hand the server over.

Who creates invites is a setting of the server: moderators and above, or
every member (guests excepted while guest mode is on). Members who may invite see and revoke the invites they made
themselves, under the dialog that makes them in both clients and on the page for it on Android; someone
else's is to them like one that is not there. An
invite that brought someone in is not deleted when it is revoked, but ends
there and then and is no longer listed, so that `member_info` can still say
who let them in. What a member may do in one channel is not a role but a list
for that channel, with eight things that can be listed: `view`, `send`,
`react`, `attach`, `mention_everyone`, `manage_messages`, `speak`, `share`.
See [Who may see what](#who-may-see-what). A plain member whom a channel's
list lets manage messages deletes those of other plain members there, not
those of anyone above. There are no roles a server defines for itself; a
group is a named set of members that such a list can name, and gives no
authority.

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
  it, like every SFU without end-to-end encryption. Messages in channels are
  stored in plain text on the server; those between two people are not where
  both have a client that seals them
  ([Direct messages, encrypted](#direct-messages-encrypted)).
- The web client keeps the private key in browser storage, guarded by a
  strict content security policy (scripts only from the server binary; the
  one addition is `wasm-unsafe-eval`, which lets the page compile the
  WebAssembly of the voice gate and does not allow `eval`). A
  server operator serving a modified client could still steal keys of people
  who use *that* web client; the desktop app (`desktop/`) removes this: it
  carries its own copy of the client and loads no code from servers.
- An identity file is never sent by the web client either: a file
  attached, pasted or dropped in the chat, put in a channel's files or
  dropped anywhere on the window is read (up to 64 kB) and, where it holds
  a key (`lib/idfile.ts`: JSON that says it is one or carries a secret),
  held back and offered to be taken instead, after asking. An identity it
  replaces is kept in the browser beside it
  (`schatter.identity.previous.<first 8 of its key>`). In a browser the key
  lies in the site's storage as it is: a page has no keyring to ask. A file
  with a password on it is the way to carry it around.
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
  `#rrggbb` or none, a share's title by the server's rule for one and only
  for someone who shares (else the share is shown without a title), and
  every list to an end. A frame that does not read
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
- What came sealed is opened as the core opens it (`client/src/lib/dm.ts`),
  and shown as a text only if it does. Whom nothing is written to in the
  clear any more, and in which conversation, is kept in the browser's storage
  (`schatter.sealed.<server id>`, `schatter.sealed-talks.<server id>`), 4096
  people a server, and past that everyone counts. Another window is asked
  before somebody counts as not among them. It stays when the server is taken
  off the list. Whose a conversation is stays known for as long as the page is
  open. As in the core one answer decides what goes out, what the head says
  and what is taken for a channel (`peerOf`), and in doubt nothing goes out.
- Encrypted channels (`client/src/lib/mls/`, only where a server lists `mls`):
  - The module runs on a worker for as long as a connection lasts, one for
    each server, and is fetched for the first of them. `exit.ts` is not in it:
    the last look at each frame (`sendRaw`) has to hold where no such
    channels are listed too. The same rule as `mls/src/exit.rs`, by the same
    vectors, and by 6000 damaged frames in `encrypted.check.mjs`.
  - A device that begins anew (renewed, damaged or gone) keeps of a channel
    its keys and whom its person has not said yes to. Where a channel's entry
    does not read and its keys do, everybody in it is asked about
    (`Machine::open`), since who was left to look at is not known any more.
  - Where something else works with a copy of this device's state (a browser
    profile that was copied or restored; `Event::Copied`), this one becomes a
    new device and connects again by itself, once in 24 hours for each server,
    which is kept with the state. A second time it stops and says so
    (`encrypted.copied`), until its person presses the button, also
    after a reload: a server that lies can bring the event about.
  - The yes to who is new goes with the names that were on the screen, and is
    held against those who are new then (`Desk.accept`). If there is somebody
    else among them it counts for nobody, and the longer list is asked about.
  - Letting in, taking out and leaving sign a list made from the server's
    newest one, asked for at that moment. Nothing is signed if that one leaves
    out somebody who is in the group and is not the one to go.
  - State and keys lie in IndexedDB, one database for each server and
    identity, each value sealed with a key that follows from the identity's
    secret (`shelf.ts`): in the desktop app it is closed where the identity
    is, with no second key to lose. What a call to the module asks to store
    is one transaction, and nothing of it is sent before that is on the disk.
    If it cannot be stored, the worker ends and begins again from what is
    there, after 5 s and then twice as long each time, five times.
    The list behind the bell and what is remembered of one's own messages
    are kept without the words of such a channel.
  - Several windows of a browser are one device. The one that holds a Web Lock
    has the module; the others ask it over a `BroadcastChannel`. Its lock
    falls to the next when it goes. A browser without Web Locks, which a page
    has over HTTPS alone, has no such channels and says so.
  - It keeps for each channel beside the module's state its name, 200 lines
    of what happened, and until when it is known, and of one's own devices
    which were seen. Messages that wait for a key wait 10 s as they arrive,
    and what is written 2 minutes.
  - The server counts no mentions there, so the client looks through what is
    unread: 200 messages a channel and 2000 a connection, one channel after
    the other. Past that the count has a `+`.
  - What was written before this device had a key is one line and not a row
    for each, and no more of it is asked for.
  - An open channel of this kind that goes, by whatever a server says, is
    followed by none: whoever was typing would go on in one that is not
    encrypted. It stays open over a lost connection until `mls_ready` came.
    The lock in the list stands for these channels alone; one that not
    everybody sees has another sign.
  - `mls_gone` ends a channel only with a signature that holds, over an action
    that says so, and not with one from before this device knew the channel.
- A server that lets the client in and drops it within 30 s is tried
  again with growing waits, and given up on after 8 rounds, like one that
  cannot be reached.
- `client/scripts/hostile-server.check.mjs`,
  `client/scripts/encrypted.check.mjs` and `client/scripts/hostile.check.mjs` run the real connection against a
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
  conversations, pokes (three, then one every twenty seconds), saying that one
  can open sealed messages (three, then one a minute), what a screen share is called
  (five changes, then one every five seconds), the stills of a camera
  (three, then one every twenty seconds); and to what is large to put together: pages of history,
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
  1000); the lists of invites and of bans show the newest 1000. A server has
  at most 500 channels and 250 groups, a member is in at most 50 groups, a
  voice channel holds 50 people. The places of the channels are counted
  anew from 0 whenever one is moved, so they never outgrow what a request
  may name. A connection in voice may send from 32 addresses in its life:
  the media library keeps each one, and goes through them at every step. A
  member is part of at most 100
  conversations in which nothing was ever written; opening one more lets
  the oldest of them go, which loses nobody anything. The list of who reacted to a message
  shows 2000 and says when there are more (`more`, which no client here
  reads yet). A thumbnail is at most 64 kB
  and 1024 pixels a side, as its file states it (one thumbnail may stand
  for several of the author's files, a file is attached once; PNG, JPEG, GIF, WebP;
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
  before the database is asked; the ids to be fused by their number (ten,
  counted before anything is looked at) and that none is there twice; a
  gift's number and receiver; the group by whether it exists. What a member holds has an end (200 cases, 640
  items; the items are listed whole in `ready`, about 42 kB at most, and
  nowhere else), a gift is at most 10, a day earns at most 4. What a
  request about cases costs does not grow with what the member holds
  beyond one count over their rows (at most 640, by index, when opening):
  the frames it causes carry the change and never the list, and the
  server reads the list only to write a `ready`. Authority is asked of the database at each request: the
  owner's for the settings and gifts, each member's role at every look at
  who is in voice. Opening, wearing, throwing away and fusing (ten small
  frames to the member's own devices) draw on a budget of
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
- **Encrypted channels** (only under `--trial-encrypted-channels`). Every
  part of a commit is measured before it is decoded, and paid for before
  OpenMLS sees it: 20 commits at once and one every ten seconds, coming in
  by oneself, and whatever else nobody asked for and no keeper made, 10 at
  once and one every ten minutes for each channel, of 2.5 MB at once and 50
  bytes a second, and 60 at once and one every 30 seconds over all of them, stating a device or a new
  key package and taking a device back 10 a day each, `mls_bad` 5 at once
  and one a minute; what goes out to everyone draws on `relay`, and what is
  asked for on `reads`, one for every 512 kB. Ten devices a person, 200 a
  group, 100 people a channel, 50 such channels, 10 000 ids that are never
  taken twice. Of each channel 500 commits are kept, 90 days and 16 MB with the
  welcomes that wait. An empty or missing list lets nobody in. A commit has
  to be made by the device the connection said it is, and that device to be
  on its person's list; whoever it adds has to be on the channel's, with a
  device the server knows, and no guest; whoever it takes out off it, or
  a keeper does it, or it is one's own or a device that is gone; and one
  that does nothing but renew keys is taken only when they are old. A
  message, an edit or an ephemeral message is taken only from who is in the group, under
  its current epoch, and not while somebody is to be taken out.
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
  timed out, and a moderator unless members may invite (and then no
  guest while guest mode is on); decided at each
  use, in the one transaction that takes the use and writes the member,
  so a use is never spent on nobody. A ban is lifted or replaced only by
  someone at or above the rank of who made it. A
  moderator reads in the audit log what was done to people and what was
  done in channels they can see; each entry records which channel it is
  about. A block holds for edits and reactions as for messages, and a mention by
  someone blocked is not counted. A mention of someone who cannot
  see the channel is refused, except of the author of what a message replies to,
  whom clients name unasked: the reply is taken and they are not pinged. An edit is held to the rules for mentions
  only in what it adds. An action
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
  video `--screen-max-mbit`, a camera `--camera-max-mbit`), because everything a participant sends is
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
  or to share names what it refuses, so a client stops waiting. What a
  share is called (see [Screen sharing](#screen-sharing)) is one line of
  at most 64 characters, held to its rule before anything else is looked
  at, and changing it has a budget of its own, because every change is
  told to everyone who sees the channel; a title that is the one already
  shown tells nobody, and neither does a request from someone who shares
  nothing, which is refused. It is the sharer's only, decided from who
  shares now, never from what the frame says. How many screens and cameras a
  channel shows and one person watches has an end (see
  [Cameras](#cameras)). A still is taken only from someone whose camera is
  on, is held to its form without being decoded, costs from a budget of its
  own, and is sent to nobody outside the call; at most one of each camera is
  kept, in memory.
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
  each `file_begin`, each file of theirs once and as 16 kB at least (as
  for the day and the quota), uploaded and not yet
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
  it is complete. One data directory is one server's: a lock on
  `schatter.lock` in it is taken before the database is opened (opening
  migrates it), and a second server stops there. A database with no
  server key next to stored files is not the database of that directory
  (an empty file, a copy of `schatter.db` made without its journal while
  the server ran): the server does not start on it, since it would be a
  new server and the sweep of files no upload names would remove them
  all. That sweep removes at most 16 files without asking how many are
  stored; when more than that, and more than half of what is stored, are
  named by no upload, none is removed and the log says so.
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
   day (or until it is lifted) and in memory only, newcomers from the
   network addresses the person is connected from when the ban is made:
   members there, the owner among them, still get in, and banning someone
   who is not connected refuses no address. Whoever gets hold of another invite from another address is
   back in.
2. On `--open` servers that gate does not exist. New identities are
   throttled there (three per address per hour, `--max-joins-per-hour` in
   total), which slows a flood and does not stop a patient one. An unlimited
   invite link in the wild has the same weakness until it is revoked.
3. A UDP flood at the voice port degrades voice for everyone; the engine is
   one thread. This is inherent to any UDP service without upstream
   filtering, but per-source limits would raise the bar.
4. The server key and all messages are in the database in plain text; a
   backup is as sensitive as the server. What is deleted is overwritten in
   the file (`secure_delete`), though the journal beside it
   (`schatter.db-wal`) holds it until its room is used again or the server
   stops, and not what a version from before that
   deleted: `VACUUM`, with the server stopped, takes that away too.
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
    What changes what people may see sends everyone everything at once.
    What does not depend on the reader is read and written out once for
    all; the rest is read for each. Measured with half the members online:
    about 50 ms at 300 members and 250 ms at 1000 (it was 500 ms and 3.2 s
    when all of it was read for each), so an admin's burst of thirty such
    changes still holds up chat, logins and voice signalling for some
    seconds on a large server (not voice itself). Unsent data is capped per connection, but a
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
    it. Whoever presents a claim link in the very instant `--reset-owner`
    replaces it is refused as the owner, but was written down as a member
    first and stays one without an invite; they held a link that would
    have made them the owner. A moderator may lift a timeout or a mute in
    voice whoever gave it, the owner included, unlike a ban: the server
    does not write down who gave one.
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
    of the day it is built. Releases are signed for the updaters of the two apps alone; `SHA256SUMS` lies
    next to what it sums, so it shows a broken download and not a
    replaced one. Build provenance is attested only while the repository
    is public: GitHub offers no attestations to a private one without
    Enterprise Cloud. The desktop app and the native client update
    themselves only to a package the release key signed, but a package
    loaded by hand is checked by nobody: the first one, one behind the
    link shown to a copy that cannot replace itself, and the native
    client's deb, rpm, tarball and program alone, which no server lists
    and the release key does not sign. Desktop apps up
    to 0.1.13 still install what any server they are connected to hands
    them, if their user presses "Update". A release key that is lost or
    stolen can only be replaced by releases that users install by hand:
    both apps know the one key and no way to revoke it, nor a single signed
    release: a server can offer one that is newer than the app but not the
    newest, or say nothing of a newer one. A certificate given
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
    A server that signs some 4096 of them itself, each with a key of its
    own, can push one out of what a client remembers as shown, and then
    hand that one out again while its time lasts. Refusing new ones
    instead would let one member silence everybody's.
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
    desktop app or native client, other users of the Rust core) is sent those
    messages and, in `ready`, the mentions it has not read there, and has
    nowhere to show them: an older web client counts such a mention in
    the tab's title and notifies about it without a place to read it.
    Closing this needs clients to say what they understand when they log
    in, which the handshake does not carry.

24. Cards and cases (see [Cards and cases](#cards-and-cases)) leave these
    open. There is no trading and no giving an item to someone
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
    minutes and throwing 640 items away twenty-one. What is fused is
    gone for good and nothing keeps what it was made of; an answer that
    is lost with the connection is not sent again, and the new item is
    then found in the next `ready`. A client that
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

    What a screen share is called is its sharer's word as the server
    passes it on: it is not signed, so a server can make one up or change
    one, as it can everything else `voice_state` says. Under Wayland the
    desktop app offers no title at all;
    what name the portal's source carries there was not looked at. The
    title is read once when the share starts and does not follow the
    window, so it can come to say something the window no longer shows.
    Whoever sees the channel reads it, not only who watches.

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
    `desktop/package.json`, since `electron-builder` asks for 7. The
    library main calls the system with (`koffi.node`) and its loader lie
    beside the asar, because a library has to be a file: on Windows the
    asar is checked and they are not. Who can write there can also replace
    the program itself.

    The key to talk while another program is in front, in both clients: on
    Windows a program that runs as an administrator hides its keys from one
    that does not, so in a game started that way the key is not heard. On
    X11 the lock of the screen is known where the desktop says it over
    D-Bus (GNOME, KDE, Cinnamon, MATE, Xfce; as a signal, and asked once
    when listening begins, tried with xfce4-screensaver); under a locker that says
    nothing (i3lock) the key talks on the locked screen for as long as it
    is really held. A pad key on Windows is heard with Num Lock on only, and
    the pad's Enter cannot be told from the large one there: the desktop app
    refuses it, the native client knows one Enter only.
    Under Wayland a key the desktop chose is taken from every other program
    during a call, and whether a desktop reports the release is its own
    matter: tried here against a stand-in, not against KDE or GNOME. One
    that says `Activated` and never `Deactivated` leaves the microphone open
    after the key was let go, until Schatter's window is left or come back
    to, the screen is locked, the switch is turned off or the call ends:
    nothing else on such a desktop says whether a key is down. The voice
    panel shows meanwhile that one is heard.

    In the native client: once 64 sends wait for a server that stops
    reading, what else goes to it is refused, a game's move among it (the
    person is told) and the leaving of a call, which is then left by
    dropping it, out of turn with whatever follows. In the core's call, an
    event that is not media (connected, a track, the end) waits for room
    in the call's queue of events, and the media wait with it; that queue
    is emptied by the network thread, which waits for no server any more
    but still for the window when a server floods it with frames, and for
    a sound card being opened. A server removed and added again while a
    call on it is being joined may be handed the call that was begun
    before; its signalling then fails, and it ends when it has not
    connected in time. A download is held in memory until its hash is
    checked, at most two at once, each no larger than the size its message
    signed (and 2 GB); it is not streamed to the file. Under Wayland,
    switching a share's sound on or off while it runs makes a new share,
    which asks for the screen again where the desktop gives no token (the
    wlroots backend does; GNOME's and KDE's were not tried). Sharing a
    window under Wayland, a DMA-BUF-only desktop, a window that changes
    its size, a screen that changes its size under
    `xdg-desktop-portal-wlr` 0.8.1 with Sway 1.11 (the backend mostly
    dies over it, with a protocol error of its own, and the share ends in
    words; the program does not start it again) and a desktop whose stream goes quiet without ending (nothing
    but a 10-second wait for the first picture catches that, and a screen
    that does not change may rightly send nothing) were not tried or are
    not handled; see `native/RELEASE.md` → "Not tried". A sound device that is lost in a call is known by its
    stream's error alone: one that goes quiet without one (a driver that
    stops calling) is not made up for, only drained by the timer. Opening
    the output again does not start the echo canceller over; it finds the
    new delay by itself, and until then some echo may pass. A chosen
    device that is listed and does not open is tried five times, each a
    short break in what plays on the default. A card thread that hangs
    while it opens a device again is not waited for when the call ends,
    and until it answers no other is started: the next call then has no
    sound and says so, and gets it once the thread answers. The fall back
    to the default device and the way back were tried with ALSA's `null`
    devices and with a stream's error made up, never by pulling a real
    plug. Which programs a share carries the sound of is chosen on
    Linux only (on Windows it is all that is played but this program's own), and by name: two
    programs of one name are one, and a program that names itself as
    another is heard in its place. The list in the share menu was looked
    at once, with two programs playing, and is not clicked through by a
    test: its parts are tested, and the sink with a program picked and
    let go. With many programs the menu is higher than it may be and
    scrolls. On
    X11, and on Windows before 10 1903 or where Windows.Graphics.Capture
    is lost, a shared window is read from the screen where it stands, so
    whatever lies over it is shared too; the share menu says so where it
    knows. The capture on Windows was never used on a desktop: the tests of
    GitHub's Windows runner read its screen of 1024 × 768 with
    Windows.Graphics.Capture, with DXGI desktop duplication and with GDI,
    and a window alone with the first (`tests/windows_capture.rs`,
    December 2026). Not seen: a graphics card, several monitors, the
    pointer drawn from DXGI's shapes, and a capture that is lost and built
    again. The process loopback has run nowhere (Wine refuses it, the
    runner has no sound device). The yellow border has no setting yet (it
    is asked away). On Windows
    before 10 2004 the screen's sound is all that is played, the call's
    voices included, and the window does not say so. A screen the server takes away is known by a rule that was tested
    alone, not through a call. The native client shows what a share is
    called and sets none for its own: neither the window's title nor one
    that is typed. With more than 400 pictures in a log, or
    more than 256 MB of thumbnails (some 180 of the largest at a scale of
    2), the oldest rows' stay blank until the log changes or half of that
    is free again. On X11 a scale the desktop changes while the program
    runs is not followed as it should be: Rune's winit takes the window's
    scale from its monitor only when the window manager says it moved, so
    the window is made twice as large and drawn at the old scale until it
    is moved, and then a click misses what is drawn (Rune's to mend; on
    X11 one scale holds for all monitors, read at the start). The lockfile holds no crate with an advisory that
    the root lock has closed, but keeps `wasmi` 2.0.2 and `spin` 0.9.8,
    which were yanked.

    Around the code: the crowd fuzzer in `server/tests/protocol.rs` draws from one
    seed unless `SCHATTER_FUZZ_SEED` names another, and CI names none;
    `core/tests/damaged.rs` draws from a fixed seed; the libFuzzer targets
    in `fuzz/`, `fuzz-core/`, `fuzz-markup/` and `fuzz-native/` are neither
    built nor run by CI. They were run once, in December 2026, on a nightly
    compiler: the eight targets of `fuzz-core/` ten minutes each (with
    21.1 million executions of `address_identity`, 10.6 million of
    `frame_parse`, 3.9 million of `verify_sigs`, 2.8 million of
    `ephemeral_files`, 1.8 million of `http_response`, 137 thousand of
    `voice_sdp`, 72 thousand of `session_seq` and 12 thousand of
    `state_seq`: the last two make a whole server's worth of work for each
    input, 20 and 120 inputs a second), the six of
    `fuzz/` five minutes each (290 million of `media`, 34.5 million of
    `client_frame`, 250 thousand of `sdp`, 228 thousand of `http`, 151
    thousand of `proto_strings`, 23 thousand of `session`) and
    `markup_parse` of `fuzz-markup/rust/` five minutes (1.4 million). None
    found a fault in the core, the server or the parser: what they found
    was in their own targets (`verify_sigs` held an honest signature over
    fields the rules refuse to verify; `http` put its first request in
    without the peer address that the server counts by, and got a 500;
    `markup_parse` held the text shown to the length of what was written,
    where a host that is not ASCII is shown as `xn--…` and a control
    character in an address as `%xx`), and in `native/` (gap 35). Minutes are
    little for the targets that run a whole server or voice (`session`,
    `session_seq`, `http`, `sdp`, `voice_sdp`, `state_seq`): they ran at
    800 inputs a second at the most. Every kind of frame has a line in `core/tests/damaged.rs`, and
    a case in `core/tests/hostile.rs`, most of them together for the
    eighteen that had none (`file_ticket`, `eph_sent`, `eph_piece`,
    `eph_ack`, `eph_end`, `files`, `file_changed`, `dm_settings`, `poked`,
    `acl`, `read`, `notify`, `channel_deleted`, `invites`, `bans`,
    `member_info`, `presence`, `screen_codecs`): wrong types, missing
    fields, sizes beyond the bound, the same frame ten thousand times, for
    what is not there, and pieces of a file that do not fit. Not tested:
    what a consumer does with such a frame once it is passed on (the
    native client's own cases), and these frames *in the wrong order of a
    conversation* (an `eph_end` before an `eph_sent`), since the core keeps
    no conversation for them: they are passed on as they come, and the
    pieces are put together by `ephemeral::Incoming`, whose cases are in
    `hostile.rs` as well. That a server cannot make more
    estimates of a connection than ten a second, or one out of range, is
    tested on the engine's events in `core/src/voice.rs`, not through a
    server that acknowledges without end: `hostile.rs` has no such server.

    A share that follows its connection (the native client's `rate.rs`)
    was tried against the core's estimate on one machine: on a line of
    2 Mbit/s the estimate stays between 1.8 and 2.3 and nothing is
    dropped, and it finds a wider line again (`core/tests/voice.rs`).
    Not tried: a real uplink, loss without a narrow line (Wi-Fi), and
    what the estimate does next to another call on the same line. A
    screen that stood still and then moves is sent with what the estimate
    was until it has grown, some seconds; and on a line that carries
    less than the 1.5 Mbit/s an estimate starts with, the first second
    or two of a share are late or lost. A
    share that is told to send less does so within a few pictures. A
    processor that cannot keep up is given less to do: when reading,
    fitting and encoding a picture took more than nine tenths of the
    time a picture has for three seconds, *games and video* is held at
    the floor's size first, and either kind then gives up pictures (30,
    20, 15, 10, 5 a second); it gets them back, and then its size, after
    ten seconds in which the work took half the time the next step has,
    twice as long each time it fell again. This was tried with numbers
    (`rate.rs`), not on a slow machine. OpenH264 works on four threads at
    most, and 1080p of text takes them some 8 to 13 ms a picture on four
    cores at 2 GHz: sixty a second there, and no more.
    What a watched screen receives is not shown, only what a share sends.
32. Moving from the desktop app to the native client
    (`native/src/migrate.rs`) takes over what the desktop app keeps in
    the page's `localStorage`, read from outside from Chromium's LevelDB
    files. One's own sounds of the soundboard, which are in IndexedDB
    (`idb.rs`: records and file references of Chromium's own, values that
    V8 serializes, files one each in a folder beside the database), are
    read from outside as bounded as the rest (at most 8192 keys, 1 MiB a
    value, 1024 records; a file only if it is a plain file of the size
    the database names and at most what a sound here may be) and kept as
    sounds of one's own like any added by hand: what does not read or
    decode is counted and said. Not taken: the
    web client's voice threshold (its scale is not the voice gate's), and
    what only a page keeps (drafts, read marks, the inbox). Chromium has
    begun to keep `localStorage` in SQLite instead (the Chromium of
    December 2026 does; Electron 44, which the desktop app is built on,
    does not): a desktop app moved to such an Electron will leave a file
    this program does not read, and says so, and the identity is then
    moved by hand (exported there, imported here). Data left by a desktop
    app that ran from source (`schatter-desktop`, not `Schatter`) is not
    looked for. The Windows side of updating itself (the installer run
    with `/S --updated`, its wait and its restart) ran under Wine
    (`native/windows-use.sh`, before packages were signed); on GitHub's
    Windows runner only the installer was run over a running program
    (`/S /RUN`).

    Where the native client stands in for the desktop app's shell: a
    second start shows the first window and hands it nothing, so
    `--address`, `--invite` and `--claim` given to a second start are
    dropped without a word (Rune hands over links only, and an address
    is taken for none on purpose). A program that is killed leaves its
    socket and its lock in the runtime directory, two small files for
    each data directory ever used, which the tests add to. That one
    program runs for one place was tried on Linux under X11 and by a test
    on GitHub's Windows runner; under Wayland it is Rune's word. The system's
    certificates are read once: one added to the store, or taken out of
    it, counts from the next start. How much of the store's files is
    read before the count of 1024 is taken is the library's to say, and
    reading them on Windows and macOS was built and tried by nobody.
    The window asks to be looked at on X11 by the window's own mark,
    under Wayland by asking the compositor (`AppHandle::focus`, which
    Rune answers with `request_user_attention`: never tried against a
    compositor that shows it, and what it shows is the compositor's to
    say), and on Windows by `FlashWindowEx`, which has not run on Windows.
    The five switches in the settings reach all three the same way
    (`attention::flash`). That an event reaches the mark is tested in
    parts (the rules, which session is Wayland's, and the mark on a
    window of the test's own on X11), not from a poke to a blinking
    entry.
    **Nobody has used the program on a Windows desktop.** Toasts, their identity in
    the registry, their click, the tray (icon, menu, a click), closing to
    the tray, the keys that mute and deafen while another program is in
    front (global-hotkey needs the window's thread to take messages, which
    was read in its code and not seen), the flashing taskbar button and
    the second start are written from the documents of the systems and
    of Rune, and checked on Windows only by the tests of the workflow
    `native.yml`, for what a runner without a person can see (`desktop/windows.rs`, `tests/windows_shell.rs`:
    what Windows' XML parser makes of hostile text, the identity written
    and taken away, a toast handed to the notification service, the tray's
    icon taking its changes, one instance per directory). What needs a
    person is the list in `native/RELEASE.md` → Not tried. A toast's click
    reaches the program only while it runs, as the desktop app's does: a
    toast left in the action center after a quit opens nothing. The desktop
    app has no link handler (`schatter:`), no start with the system and no
    overlay on the taskbar button either, so the program has none.
    Closing to the tray was tried under X11 with openbox and a stand-in
    for what shows trays; whether a window hidden under Wayland comes
    back as it went was not.
    The encoder on the graphics card (VA-API, `native/crates/video/src/vaapi.rs`)
    was written on a machine that has no graphics card, and has since run
    on one alone: a Radeon RX 9070 (Mesa 26.3), which holds the contract of
    `tests/encoders.rs` and encodes no picture 80 wide or narrower (the
    processor does those). Intel's was never tried. It is written from libva's headers and from how
    FFmpeg and libva-utils call it, and is tried against a stand-in for
    libva (`tests/libva_stand_in.c`) that holds every call against those
    headers and answers with a stream a decoder takes. That says that
    libva is called as it is declared, and nothing about a driver. What
    depends on the driver and was not seen: whether Intel's (iHD, i965)
    and Mesa's take the packed parameter sets and slice header as they
    are and write their own quantiser into the header; whether Mesa
    hands out its surfaces or has the picture copied in; what each does
    with a bit rate or frame rate that changes between keyframes; whether
    a keyframe distance of 32767 suits their rate control; whether the
    low-power encoder of Intel's cards holds a bit rate without firmware
    it may lack; and how large a keyframe gets, since only the rate
    control keeps a frame under 4 MiB. With a libva before 2.9, or a driver
    without `vaSyncBuffer`, a card that never answers holds its own thread
    for good (not the share's). The driver runs in the program's
    own process and is trusted as any library is: a fault in memory there
    ends the program. The render nodes tried
    are `/dev/dri/renderD128` to `135`, the first that makes an encoder;
    `SCHATTER_RENDER_NODE` names another. `cargo test -p schatter-video
    --test encoders -- --nocapture` holds the stream against a real card
    where there is one and says so where there is none.
    The encoder on the graphics card under Windows (Media Foundation,
    `native/crates/video/src/mf.rs`) has never run on a graphics card: it
    was written on Linux and run under Wine 9, which lists no H.264
    encoder at all, and on GitHub's Windows runner, which lists none on a
    card, so there only the start of Media Foundation, the listing and
    the way back to software were seen. Microsoft's encoder in
    software, which needs no card, is put in a card's place there, behind
    the trial and every check (`the_systems_encoder_passes_what_a_cards_has_to`
    in `mf.rs`, at four sizes): written in December 2026 for this code and
    not yet run with it (an earlier way to the same encoder, since taken
    out, passed the same test there). What is not Windows' (the order of the
    calls and events of an asynchronous MFT, the thread, every wait, the
    checks and the parameter sets written again) is tested on Linux
    against a stand-in MFT made of OpenH264, which proves the model and
    nothing about a driver. Not seen: whether Intel's (Quick Sync), AMD's
    (AMF) and Nvidia's (NVENC) MFTs take pictures in system memory without
    a Direct3D device (AMD's is said to want one; then it fails to open
    and the share is encoded in software); whether they take
    `eAVEncH264VProfile_ConstrainedBase`, or only baseline, and write
    picture order type 0 or 2 (others are refused); whether they keep the
    times of the pictures; whether a forced keyframe comes with that
    picture or later; whether they change the bit rate between keyframes
    through `CODECAPI_AVEncCommonMeanBitRate`; whether they hold one
    picture back (each picture then waits a frame's length, 20 ms at
    most, and goes out with the next); how they behave on a laptop with two cards (the
    first Windows sorts is taken, and nothing names another); and what an
    MFT's `BeginGetEvent` callback does when Media Foundation is shut
    down under it. A driver that never returns from a call keeps a thread
    for as long as the program runs. A real machine with each of the
    three is to run `cargo test -p schatter-video --test windows_encoder
    -- --ignored --nocapture` (which encoders Windows lists; the contract
    of `tests/encoders.rs`; 240 pictures of 1080p at 60, the time each
    takes and that each decodes; twenty encoders opened and closed), and
    then a share with "Encode shares on the graphics card" switched on,
    watched in a browser and in this client, for a few minutes, while the
    connection changes its rate (the bit rate followed without a
    keyframe), a viewer joins (a keyframe at once), the window shared
    changes its size (a new encoder), the display sleeps and the screen
    is locked, in a debug build (`cargo run`, which keeps its console)
    so that the line saying why the card was given up, if it was, can be
    read; the line under one's own share says who encodes it.
    What stands around a card on either system was tried against stand-ins
    made of OpenH264 (`card_stand_in.rs`: a card that works, is late, says
    nothing, fails, panics, never returns, and hands back what is no
    stream, another stream or another picture). It costs the copy and the
    decoding of every frame, some 4 to 6 ms at 1920 × 1080, so that a card
    saves the processor time for text and code and hardly any for games
    and video, until cards have been seen to work and the decoding can go.
    A card that writes Main or High whatever it is asked is left at its
    trial. And while a shared window is dragged to another size, each size
    has its trial.
33. Films in the native client (`native/src/film/`) are played as far as
    a browser plays most of what people attach (H.264, VP8, VP9 and AV1
    in MP4, in fragments or not, QuickTime, Matroska or WebM, with AAC,
    MP3, Opus, Vorbis, FLAC or PCM; sounds in Ogg, FLAC, WAV, MP3, ADTS
    and the same containers), not further: HEVC pictures, AV1 of the
    professional profile (12 bits, 4:2:2), and AC-3, E-AC-3 and ALAC
    sound, are not decoded (a film of those is a file to download, or
    plays without its sound, and says so). Decoders of HEVC in Rust exist
    (`rust_h265`, `rusty_h265`) and were left out: the browser client
    does not decode HEVC in software either, they are new, and HEVC's
    patents are licensed in pools for a fee (`native/RELEASE.md`). Nor are
    interlaced H.264, AAC of more than two channels, the SBR and PS of
    HE-AAC (its core is played), MPEG audio layers I and II, A-law and
    µ-law, Vorbis in MP4 or Opus of more than two channels. One file
    plays at a time, where the browser plays every one asked. A film's
    pictures are decoded on one thread in software: a film of 4K at 60 a
    second in H.264, of 1080p at 30 in VP9 (some 60 ms a picture without
    SIMD) or of 720p at 30 in AV1 (some 45 ms) outruns it and falls
    behind its sound, then goes on from the last keyframe due once a
    second late; a film whose keyframes are far apart (a browser's
    recording) then stands until the next. Seeking in such a film decodes
    everything from the keyframe before. OpenH264 holds up to 16 pictures
    for reference, of a size the checks bound (4096 × 2304), some 230 MB
    at worst, `fabric_vp9` nine frames of 16 bits a sample, some 290 MB,
    and `fabric_av1` eight references and the copies its filters make,
    some 450 MB (estimated from 97 MB measured at 1080p, not measured at
    the bound). `fabric_vp9` 0.1.1 is young and of one maker; it was
    checked here against libvpx to the byte on one stream and against
    random damage (no panic in 400 damaged streams), not against the WebM
    project's test vectors. `fabric_av1` 0.1.1, of the same maker, is two
    days old on crates.io; it was checked here against dav1d to the byte
    on six streams of libaom, SVT-AV1 and rav1e (10 bits, 4:4:4, film
    grain), and attacked as below, not against the Argon or libaom test
    vectors; it has no `unsafe`, but does not forbid it. The time of an
    Ogg packet is its page's, spread evenly over the
    packets the page ends: a seek lands within a page of where it was
    asked. An MP3's encoder delay (LAME's tag) is played, not left
    out as a browser leaves it. That the film's sound and pictures stay
    together was measured against the clock of the mixer (and the wall
    where there is no sound), not seen and heard on a real sound card and
    screen.
34. Screens in VP8 in the native client (`native/crates/video/src/vp8.rs`)
    rest on two young crates, `vp8-encoder` and `vp8-decoder` 0.1.3, of
    one maker: their output was checked here against libavcodec and
    libvpx (the same pictures, to the byte) and in Chromium, the decoder
    against random damage; the WebM test vectors were not run here. The
    encoder is one thread without SIMD, about four times OpenH264's time
    for a picture (39 ms for 1080p on the machine it was measured on), so
    a share of 1080p that has to go in VP8 gives up pictures or size on
    most processors; there is no VP8 on a graphics card. Once a viewer of
    the call needed VP8, every share of that call is in VP8, as in the
    web client, also after that viewer left. A VP8 screen carries no
    colours of its own and the server's library does not pass on the RTP
    extension that would (`color-space`), so a browser's screen in VP8,
    which Chromium makes in full range and BT.709, is shown here as every
    browser on the server shows it, as BT.601 in limited range: darker,
    and a little off in hue. The notices of the libraries in the packages
    (`THIRD-PARTY-NOTICES.txt`, made by `native/packaging/notices.sh`,
    in every package of the program beside its licence, and named in
    Settings → About) are the texts the crates themselves carry: the
    `NOTICE` of the two VP8 crates (the licence of RFC 6386's code),
    OpenH264's and libopus's where their source is, `LICENSE-VP9` and
    `LICENSE-AV1` with the patent licences of `fabric_vp9` and
    `fabric_av1`, and the MIT, Apache-2.0 and MPL-2.0 texts. What stays
    open: 32 packages carry no text of their own (the Symphonia crates,
    under MPL-2.0, `taffy`, `wasmi`, `openh264`, `clipboard-win` and
    others); for them the file names the licence and, for MIT,
    Apache-2.0 and MPL-2.0, gives the standard text without their
    copyright line, and for `clipboard-win` (BSL-1.0) no text at all. The
    list is of every package of the program for both systems, not of the
    ones one system's build links. The libraries the program loads from
    the system (Vulkan, ALSA, PipeWire, X11 and the others the packages
    name) are not carried and have no notice here; nor has anything that
    is no crate (the web client's emoji data). That the texts are all
    that those licences ask for has been judged by no one with standing
    to say so. It was not tried against Firefox, nor on Windows.
35. What reads anyone's bytes in the native client was attacked in
    December 2026 (`native/src/attack.rs`: good samples damaged at random
    for a fixed time, with a watchdog and a count of memory, minutes a
    target; `fuzz-native/`: libFuzzer on the MP4 and Matroska readers, on
    every container of a sound and on the LevelDB and IndexedDB readers),
    which found and
    mended a GIF whose frame was 8 GB, sounds whose MP4 tables asked for
    32 GB or whose one sample for 2 GB, an MP3 whose ID3 tag named a
    frame of 2 GB and a FLAC whose comment said 800 MB (once the sounds
    of the chat were samples too), and LevelDB tables that unpacked a block without end or made
    keys of hundreds of megabytes. Later the five targets of `fuzz-native/`
    ran ten minutes each, on a nightly compiler (`film_mp4`, `film_mkv`,
    `film_sound`, `leveldb_dir`, `idb_dir`, with 6.4, 9.2, 3.3, 6.8 and 2.9
    million executions; `film_mp4`, `film_sound` and `film_mkv` again after
    the finding, which is what these are). They found one thing: a sound of raw samples in an MP4 whose
    edit list begins the track before the film did was indexed with samples
    at times below zero (`pcm_samples`), which the index promises none
    are; they are at zero now, with the file as a test
    (`native/tests/findings/`, also a seed of the targets). The Ogg
    files of the soundboard's decoder were open: symphonia makes a Vorbis
    comment as large as the 32 bits the file states (an Ogg file whose
    comment said 2 GiB made 2 GiB, measured), in a Vorbis stream, in an
    Opus stream's `OpusTags` and in the metadata blocks of an Ogg FLAC
    stream, and also a picture in a comment, which is a FLAC picture block
    in base64 whose own lengths it makes the same way; `sizes_hold` now
    walks the pages, puts the packets together, and holds each comment
    and each such picture to its packet (a page's checksum is not looked
    at, so a file whose pages are damaged is refused too, which is no
    harm). AIFF is not open: symphonia is built here with its WAV reader and
    without its AIFF reader, so a file in AIFF is no sound and costs what a
    file of its size does, as a test measures. The C libraries (OpenH264,
    libopus) were attacked through the program's own checks, not under a
    sanitizer, and what they allocate is not counted. The `image` crate's
    decoders are trusted within their limits. AV1 films were added to the
    attack on films when `fabric_av1` came in (four of them, of 8 and 10
    bits, 4:2:0 and 4:4:4, in WebM, Matroska and fragments): five minutes,
    83 843 inputs, nothing found, 43 MiB at most alive and 255 ms for the
    slowest; and the decoder alone, built for release, was given 1 800
    streams of six encoders' damaged at random and cut short, without a
    panic, 160 ms for the slowest unit. `fuzz-native/` takes the AV1 films
    as seeds of its container targets; with no nightly compiler here they
    were not run under libFuzzer again. The player's own thread
    (seeking, pausing, the clock) was tested with films that read, not
    attacked; what it decodes was. In the core, `purged` and `deleted` are
    applied to the state, not only passed on, so they are not in
    `Frame::bounded`: the user, channel, id and signature they carry are
    passed on at whatever size a server sends, up to the 16 MB of a frame.
    The state compares them and keeps none of it, and a `deleted` whose
    fields are no ids counts as unsigned; a program that shows them as
    they came shows what the server wrote.
36. Rune's two crates built from a copy (`third_party/rune/`,
    `native/RUNE-CHANGES.md`) are carried by hand: every move of Rune's pin
    is a fresh copy of them at the new commit with the four changes made
    again, then `native/rune-tests.sh`, the native checks and a
    measurement, and nothing does it for us; while it is not done, the
    copy keeps Rune's fixes in those two crates out. X11 frames go through
    shared memory only where the connection passes file descriptors: a
    remote display (over TCP, or forwarded over ssh) falls back to the
    socket, as it was, and only a local Xvfb and TCP to localhost were
    tried, not a real network. Under Wayland and on Windows only the first
    and third changes apply: they are in the painter that X11, Wayland and
    Windows share (`render/cpu_boot`, called from
    `window/linux/cpu_frame.rs` and `window/win32/cpu_frame.rs`), while the
    second is in X11's frames alone (Wayland hands the compositor `wl_shm`
    buffers, shared memory already; Windows draws into a DIB). X11 and
    Wayland were measured, Windows was not: the program as it is kept
    costs about the same on both, watching a screen of 1280 × 720 at 30
    takes 28 to 31 % of a core on Wayland (a headless Sway with the
    pixman renderer, no graphics card, twice) and 28 % on X11
    (`MEASURE_DISPLAY=wayland ./measure.sh`, `native/RELEASE.md` has the
    table). There was no build from before the changes to run under
    Wayland, so what they gained there is not a figure, and a real
    compositor with a graphics card has not been run either.
37. Guest mode (see [Guests](#guests)) leaves these open. A guest is still
    sent the whole member list, in `ready` and with every `member` frame:
    names, roles, the ids of the groups people are in (not the groups'
    names), pictures and who is online; `members_get` names anyone whose id
    they have. A shorter list is stage 2 of
    [design/guests.md](design/guests.md). A picture or a sound at
    `/api/avatar/` and `/api/file/` is served to whoever knows its hash,
    logged in or not. A message in a channel open to guests that answers an
    older one names the id of a message the guest cannot open: they learn
    that it is there, not what it says. `seq` (gap 14) tells them how much
    was written before they came. Whoever has seen a channel as a member
    and is made a guest again keeps what their client has kept, and keeps
    their cases and items. An ephemeral message is not stored, so it begins
    no conversation: a guest cannot answer one until something else was
    written. For those who joined before version 17, `join_seq` is found by
    the clock: if the server's clock was once set back, it can be off by
    what was written meanwhile. With the mode on, a frame of a channel
    without a list costs what one with a list always did: a read of who
    the members are.
38. Bots (see [Bots](#bots)) leave these open. Who is a
    bot is the server's word, as roles are: a hostile server can call a
    person one, or a bot none, but not put a command under a message its
    author did not sign. A command names no bot: where two in a channel
    know `/help`, both are asked. A bot can still have a picture of its
    choosing behind its card.
39. Cameras (see [Cameras](#cameras)) leave these open.
    - A still is a JPEG as its sender made it. This client's holds nothing
      but the picture (it is made from the picture's points), but the server
      does not look whether another client's names a place or a device, and
      passes it on.
    - Who watches a camera is told to everyone who sees the channel, in
      `voice_state`, as with screens. The clients show it to the person
      watched only.
    - In the desktop app any press in the window lets the page ask for the
      camera within ten seconds. A page that was taken over could use a
      press meant for something else; the camera's own lamp is then the only
      sign.
    - The native client reads cameras through V4L2. Laptops whose camera is
      only reachable through libcamera (Intel's IPU6 and the like) show none,
      and the desktop's camera portal is not asked, so the program does not
      run in a sandbox that hides `/dev/video*`. Under Linux it was run
      against a stand-in for the kernel's interface
      (`crates/video/tests/v4l2_stand_in.c`), not a camera.
    - Reading a camera on Windows was compiled and never run.
    - The Android app shows others' cameras and sends none. No version of
      any client was tried with a camera on a phone, in Firefox or in
      Safari.
40. The key in a keyring (see [Identity files](#identity-files)) leaves these
    open. Any program that runs as the same person can ask the keyring for
    it, or read it from the running program. Files that lay open before are
    replaced and not wiped, so their blocks can be read from a disk until
    something is written over them; so can files put aside as unreadable
    (`identity.unreadable.…`), which are kept as they were. Copies in
    backups made before stay what they were. An older version of a program
    does not know a sealed key: started once more, it puts it aside as
    unreadable and makes a new identity (nothing is lost, but one is someone
    else until the file is put back). A second local account on Windows whose
    password an administrator resets loses what DPAPI sealed, as it loses
    every password Windows kept: the exported file is the way back. In the
    desktop app an identity an import put aside, or a sealed one the person
    began anew instead of, has no button that brings it back. The native
    client does take its own `identity.previous-….json` as a file, where the
    keyring still has its key. On Linux the plain key stays on the disk
    until the computer was started anew, however long that takes; with a
    keyring that forgets at every login what it was given, it stays for
    good, and the settings say each time that it waits for a restart. That a
    keyring was opened with a password before Schatter's first start since
    the computer's is not seen: it counts as one that asks for nothing, and
    the next time it is locked the person is asked, and offered to switch
    the sealing off. One put aside that no longer opens stays sealed when it
    is switched off. On KDE the
    desktop app does not seal by itself, so a key lies on the disk as it is
    until "Seal it now"; after that, whether KWallet asked for a password at a
    start is only guessed from how long it took. The native client talks to
    the Secret Service there too, and goes by whether that says it is locked. KWallet,
    KeePassXC and Windows itself were
    not tried (DPAPI ran under Wine), nor was a Mac, where nothing seals.
    A password's work in a phone's browser was not measured; the
    64 MiB may take several seconds there.
41. Several sizes of one picture (see
    [Several sizes](#several-sizes-of-one-picture)) leave these open.
    - What a viewer's line carries is judged by their client alone, in a
      browser with the server's word on what was lost. A client that asks for the large size on a line too short for it is sent that
      all the same, and loses it: the server has no estimate of its own of
      the way to a viewer and slows nothing down. That costs the viewer and
      the operator's line, no other viewer.
    - A client that says the wrong size is large, or sends one picture as
      `l` and another as `h`, is believed: the server decodes nothing. Who
      watches sees what they would see of any client that shows something
      else than it says.
    - Which sizes are looked at is told to the sender. In a channel with one
      viewer that says how large they look.
    - A keyframe asked for one size makes Chromium send one of every size it
      sends at that moment.
    - On a sender's line too short for two sizes a viewer whose own line is
      short as well is sent the large one, as before there were sizes.
    - A browser that does not acknowledge what it gets (transport-wide
      feedback, which Chromium sends) has no loss the server could tell it
      of, and goes by the way there and back only.
    - A native client has no middle size: a tile of 200 to 400 pixels gets
      its large one.
    - Only Chromium was tried as a browser. Firefox and Safari get the same
      offer; one that answers it without sizes sends its picture as it is,
      to everyone.
42. Encrypted direct messages (see
    [Direct messages, encrypted](#direct-messages-encrypted)) leave these
    open.
    - There is no forward secrecy and no way out after a theft: whoever has
      one of the two identity keys reads all of it, what was recorded
      earlier included. X25519 does not hold against a future quantum
      computer either.
    - A server can keep someone's statement to itself from the beginning.
      Two people who never saw a sealed message of each other then write in
      the clear, and are told that they do, with the server's word for why.
      The same holds for a new device, or one whose storage was cleared,
      until it reads the history.
    - The server sees who writes to whom and when, which of nine sizes a
      text has and how large a file is to 16 kB, what answers what, which
      message was edited, reactions with their emoji, and how far each has
      read.
    - A poke's line of text and what is played at a table that belongs to a
      conversation are not sealed.
    - In a browser the page comes from the server, which can serve another
      one. The page says so, and cannot do more.
    - What was opened is on the device in the clear: the first words of
      messages in the list behind the bell, the system's notifications, and
      what a person copies.
    - Whoever uses an older client next to a new one, or goes back to one,
      sees base64 there instead of texts, and nobody is told. An older web
      client leaves out the longest of them.
    - Past 4096 people a server nobody more is remembered; everyone there
      counts as if, but the conversations of the others are not known by
      their id. A server that brings a device to that could, after the
      program was started again, call such a conversation a channel. (The
      Rust programs remember 16 384 conversations.) So could one towards a
      device whose list an older version wrote, until it lists the person
      once.
    - Whose each conversation is, is known of 10 000 on a server in the Rust
      programs and of 20 000 in the web client, and until the program is
      started again (the page loaded again): what is known is not let go of
      in between, or a server could have it forgotten. Past that no other
      conversation opens, which is said, and what someone new writes in one
      is not shown.
    - A damaged list of whom nothing goes to in the clear (`sealed-dms`, or
      the browser's) is as good as an empty one: whom it named is learnt
      again from their statement or the history.
    - It was not tried on a phone, in Firefox or Safari, or with the native
      client on Windows or a Wayland desktop.
43. Joining again and the names of calls (see [Voice](#voice)) leave these
    open.
    - On a server without the feature `call`, a browser still takes a late
      answer to the join before for the answer to this one, and every client
      a late `voice_closed`, which ends the new call. The Android app waits
      up to a second there before it joins the next channel, for the refusal
      of the one before.
    - Such a server cannot say whether the call in the channel this client
      was in, or had just left, is its own old one or that of another
      device: the client joins, and the other device is out.
    - Whoever joins by hand while the way is gone unnoticed, and went on on
      another device before the connection was back, is told of that one and
      joins again by another press: the join that was lost had been sent, as
      far as this client knows.
    - Who went on on another device and had left the call there before this
      one came back, within the two minutes, is joined again here.
    - Whoever is put out of a call (`kicked`) while their connection is gone
      altogether is not told: the server forgets the call, `ready` names
      none, and the client joins again within the two minutes. A timeout, a
      ban or a channel taken away hold all the same, as the join is checked.
    - Where the call is taken up on another device in the very moment this
      one makes it anew, the word that it moved can arrive after the new
      join was sent: that join has put the other device out, and this one
      leaves too. Nobody is heard without meaning to be; one press joins.
    - The two minutes are by the computer's clock. One that is set forward by
      more than that ends a call whose connection breaks in the two minutes
      after it; one that is set back while the connection is away begins them
      anew.
44. Encrypted channels (see [there](#encrypted-channels-a-trial)), a trial,
    leave these on the server's side:
    - OpenMLS reads what strangers send inside the server. A panic there
      ends one request; an overflow of the stack or an allocation that fails ends
      the process, for everyone. `fuzz-mls/` looks for one and found none so far.
    - A commit is checked while everyone else waits for their turn: about
      40 ms at 200 devices, so a member who sends twenty at once holds the
      server up for most of a second, and then for 4 ms in each second.
      Keeping groups in memory would take most of it.
    - Fifty channels may hold 16 MB of commits each, 0.8 GB in all, which
      `--storage-quota-gb` does not count.
    - A device that is taken back by its person (`mls_device_del`), or was
      not here for 90 days, is named to the others on the server's word:
      `mls_due` carries an action, and these are none.
    - Which device a connection is, it says itself. A client can name one
      that nobody stated yet. It learns nothing by that which its person may
      not read, and commits and joins only as a device that was stated and
      whose key signed the commit.
    - A member who may read can ask for the commits from before they came,
      and so see who was in the channel then. What was written stays closed.
    - A list of more than about 55 people makes an `acl_set` longer than the
      4096 bytes `limits.meta` names. The server takes 8192 for these; a
      client has to know that.

    And on the side of the core:
    - A keeper who lets somebody in, or takes somebody out, signs the server's list as they last heard it, with
      that change. A server can have a name signed onto it that way. Who is on the list gets sealed bytes and
      no key: that takes the keeper's own commit, which names whom they pressed for.
    - The keys of a channel that ended go after 30 days only if the program connects to that server by then.
45. Encrypted channels (see
    [Encrypted channels](#encrypted-channels-a-trial)), as somebody who did not write them
    left them. The tests named here are in `mls/tests/hostile.rs` and `mls/src/crafted.rs`; those of what
    is not mended are marked as ignored.
    - **What passes by outlives its epoch for a few days on a device that was let in.** The private half of
      the key package is kept until the server says that no welcome waits, and for 7 days at most. Who takes
      the device in that time, and has what the server passed on, opens the ephemeral messages since.
    - **The instant before the yes.** The yes to who is new is for the names on the screen when it is
      pressed (`Desk.accept` in the web client). If a longer list appears between the eye and the finger,
      the press counts for the longer one. A server would have to hit that moment without seeing it. To
      take no press for a second after the list changed would close it, in every client.
    - **A keeper can empty the log in minutes.** What a keeper commits is held to the budget for commits
      alone: letting people in and out is theirs. Whoever is offline then misses what was written
      meanwhile. Anybody else needs days for it, by number and by bytes, also with
      the ten devices a day they may take back, which others then have a reason to take out.
    - **A key to join with that is none.** A member can sign one, and nobody outside can tell. The next
      device that joins is out of step with everybody, and is the one that is named for it
      (`a_key_to_join_with_that_is_none`). It mends itself as any other bad commit does.
    - **20 000 epochs, and a channel is over**, on every device that was in from the start, a restart or not
      (`Why::Full`). One member with a commit every ten minutes needs 138 days; with the server's help, hours.
    - **In the browser a yes names nobody.** The web client says yes to whoever is new by then, who need not
      be whom the person was shown. The core names them.
    - **A removal counts again when it is shown again.** A server can play a signed removal once more after
      the person was let in again, and a device takes them out for it. Left so: a server can have people taken
      out by its word alone, and can stop serving them. It only ever takes access away, everybody sees it, and
      a keeper lets the person in again with a press. To ask for a signature for persons would keep in whom a
      server rightly removed.
    - **A name the server adds to a list is signed along.** A keeper's list of who may see a channel is made out
      of the server's last one, and may hold somebody the server put there. The signature then says that the
      keeper sent this list, and not that they let everybody on it in: into the group, and so to the keys, only
      a commit of a keeper's device brings anybody.
    - A device that joined a group the server made up stays at its number. Where that is far ahead, it follows
      the real one only after a restart.
46. Encrypted channels in the native client:
    - What is kept of them stays on the disk when a server is taken off the list or an identity forgotten,
      since the history has to be there when one comes back. Nothing in the window deletes it then; only
      leaving the server does, or deleting the folder `channels/` by hand.
    - It has not run with an encrypted channel on Windows.

## Encryption

What protects what today, and against whom:

| | In transit | From the server operator | From a future quantum computer |
|---|---|---|---|
| Text in channels, login, presence | TLS 1.3 | no — stored in plain text | yes, for recorded traffic: hybrid X25519MLKEM768 key exchange |
| Direct messages, both clients of today | TLS 1.3 | yes, what is said; not who, when and roughly how much | in transit as text; what the server keeps, no — X25519 |
| Direct messages, one client older than that | TLS 1.3 | no — stored in plain text, and the client says so | as text |
| Voice and screen shares | DTLS-SRTP, always | no — the SFU could decrypt | no — classical key exchange |
| Ephemeral messages | TLS 1.3 | in a channel no — passed on in plain text, though not stored; between two people as direct messages, files too | as text |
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
- Direct messages have no forward secrecy: one key for as long as the two
  identities last. Whoever gets one of them reads everything they have a copy
  of, also from before. That, what the server still sees, and what a browser
  that gets its page from the server is worth against that server's operator,
  is in [design/dm-encryption.md](design/dm-encryption.md) §8.
- End-to-end encryption for channels (roadmap step 4, for text
  [a trial](#encrypted-channels-a-trial)) is where voice and stored messages
  get protected from both the operator and quantum attackers, by choosing a
  hybrid post-quantum ciphersuite from the start.

## Roadmap

Roughly in order. Each step is usable on its own.

1. **The vertical slice — built.** Identity, multi-server client, invites,
   text channels with history, drop-in voice, screen sharing, roles,
   built-in HTTPS.
2. **Everyday completeness — built.** There is: editing and
   deleting messages, replies and reactions; mentions, read state kept on
   the server and notifications while a client is open; files in messages
   and a file browser; direct messages; per-channel permissions and groups;
   moderation (timeout, kick, ban) with a signed audit log. Also built,
   though this step did not name them: pictures of members and of the
   server, the soundboard, and who is connected and for how long. Cameras
   are there, each a still until one asks to watch it, and screens and
   cameras come in the size a viewer has use for. Not built:
   notifications while no client is open. What was built of which phase is in
   [design/everyday-completeness.md](design/everyday-completeness.md).
3. **Desktop and mobile apps.** A desktop app for Linux and Windows exists
   (`desktop/`, an Electron shell around the same client): a tray icon,
   keys for mute, deafen and push to talk that work in other programs, system
   notifications, the identity key sealed with the system's keyring, no code loaded from
   servers. Not built: server keys verified directly instead of via certificate
   authorities, a macOS package, an app for iPhones. An app for Android
   exists (`android/`; [The Android app](#the-android-app)). A program that loads no
   code from servers and has no browser inside is begun as `native/` (Rust,
   Rune; 0.1.0 does what the web client does, in its design, on Linux
   and built for Windows); still to come there: server keys verified directly
   (Known gap 17), and macOS.
4. **End-to-end encryption.** MLS (RFC 9420) group keys per channel with a
   hybrid post-quantum ciphersuite; SFrame for voice so the SFU forwards
   ciphertext. Opt-in per channel, because it
   trades away server-side search and history for newcomers. **Built before
   it:** direct messages sealed between their two people
   ([Direct messages, encrypted](#direct-messages-encrypted)), with a fixed
   key and so without forward secrecy; they carry the number of their form
   (`enc`), so that they can move to these keys.
   Design: [design/channel-encryption.md](design/channel-encryption.md). Begun:
   the foundation and the server's part of encrypted text channels, which a
   server lists only for trying them out
   ([Encrypted channels](#encrypted-channels-a-trial)).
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
