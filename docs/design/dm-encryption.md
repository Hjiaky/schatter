# Design: encrypted direct messages

Status: built, December 2026 (feature `dm_enc`). What holds today is in
[ARCHITECTURE.md](../ARCHITECTURE.md) ("Direct messages, encrypted", "Encryption", "Known gaps");
this file says what was decided and why, and what it does not do.

## 1. Intent

A conversation between two members is hidden from the other members already. It was not hidden from
whoever runs the server, who could read it in the database, in a backup, or on its way through.
Now it is: the text leaves the writer's device sealed and is opened on the reader's.

It needs no setup, no second key and no server that can be trusted with keys. Both people are
Ed25519 keys and each knows the other's: it is their id. From two such keys both sides work out one
secret that nobody else can.

`everyday-completeness.md` (§8.1) once said that no such scheme would be built before MLS, since it
has no forward secrecy and would be left behind. That was decided again: without it, every
conversation lies open today, and what is built here is marked as version 1 in every message, so a
better one can follow without a break. What it cannot do is said in the same places as what it can.

## 2. Against whom

| Who | Before | Now |
|---|---|---|
| Whoever reads the database, a backup or the disk | reads everything | sees who, when, how long roughly |
| The server's operator, or someone who took the server over, watching | reads everything | sees who, when, how long roughly |
| Such a server, lying | could withhold and reorder, not forge | still can, and still cannot; it can also keep two people from ever starting to encrypt (§6) |
| Other members, moderators, admins, the owner | read nothing | read nothing |
| Whoever has one of the two identity keys | could log in and read the history | reads the whole history, also what was recorded earlier (§8) |
| Whoever is on the network | TLS | TLS |
| Whoever controls the device, or the page the browser runs | reads everything | reads everything (§8) |

## 3. The key

- The private half is what Ed25519 itself uses: the first 32 bytes of SHA-512 of the seed, clamped.
  The public half is the other's id, taken from the Edwards curve to the Montgomery one.
- X25519 of the two. An id that is no point on the curve, or a point of small order, gives no key,
  and neither does a result of all zeros.
- HKDF-SHA256 makes 32 bytes of it: salt `schatter-dm-v1`, info
  `schatter-dm-key-v1\n{server_id}\n{channel_id}\n{lower id}\n{higher id}`. So the same two people
  have another key on every server, and the key of a conversation is no use anywhere else.

Using one key pair to sign and to agree is a thing to be careful with. It is done here as libsodium
and Signal's XEdDSA do it, over the same scalar with separate hashes: what is signed always begins
with `schatter-…` and the hash in the signature takes the prefix of the seed, the agreement goes
through HKDF under strings of its own, and nothing that comes out of one goes into the other. The
gain is that there is no key to hand out, and so none a server could swap for its own: the key the
name stands for is the key that is used.

The libraries: `x25519-dalek`, `ed25519-dalek`, `hkdf` and `chacha20poly1305` in Rust,
`@noble/curves`, `@noble/hashes` and `@noble/ciphers` in the browser. All of them were in the lock
files already. No cryptography is written here; `core/tests/dm-vectors.json` holds both sides to
the same bytes.

## 4. A message

What is sealed is

```
length (2 bytes, big endian) | inner meta | "\n" | text | zeros
```

The inner meta is empty or one line of compact JSON with what of a message's `meta` is content: a
bot's commands (`cmds`) and an invitation to a game (`game`). The zeros fill it up to the next of
these sizes, in bytes: 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 24576. So all that shows of a
message's length is which of nine it is, and most messages are the first. The last one holds 4000
characters of four bytes each with the largest inner meta.

It is sealed with XChaCha20-Poly1305 under a nonce of 24 random bytes, and what is bound to it is
`{purpose}\n{server_id}\n{channel_id}\n{author}\n{message id}`, where the purpose is
`schatter-dm-msg-v1` for a message, `schatter-dm-edit-v1` for an edit and `schatter-dm-eph-v1` for
an ephemeral message. A text can therefore not turn up under another id, under the other person's
name, in another conversation or as something it was not.

On the wire `content` is the base64 of nonce, sealed bytes and tag, and `meta` is
`{"enc":1}` or `{"re":"…","enc":1}`: which message it answers stays visible, because the server holds
a reply to a message that is there. `at`, `all` and `here` are left out: a conversation notifies its
other person anyway.

The author signs what is on the wire, as with every message. The server checks that signature as
before; a client checks it first and opens afterwards. Two people share one key, so the seal alone
would not say which of them wrote: the signature does.

An edit is sealed anew, with a new nonce, and also where the message it changes was not.

What opens and is not text a server would have taken (no UTF-8, nothing but white space, more than
4000 characters, with a NUL, a padding that is not zeros, a `meta` that does not read) counts as not
opened. Both clients draw these lines at the same place, down to what counts as white space and how
a number may be written, or one would show what the other calls damaged:
`core/tests/dm-vectors.json` holds both to it.

## 5. Ephemeral messages

Text goes the same way. Files too: each is filled up with zeros to a multiple of 16 kB and sealed
whole, `nonce | sealed | tag`, bound to `schatter-dm-file-v1\n…\n{message id}\n{its place in the
list}`. The outer list says of each only what the server needs to pass it on, `{s, h}` of the sealed
bytes; the inner meta lists name, type, size and hash of the original. The limit of 8 MB counts the
sealed bytes, so the originals may have a little less.

## 6. Can the other one read it?

A client that reads sealed messages leaves a statement with the server, signed by its identity:
`schatter-dmkey-v1\n{server_id}\n{enc}\n{ts}`, `enc` being the newest form it reads (1). The server
keeps one for each member and passes it on with the member (`dm_key`). It carries no key: there is
none to carry. It says that this person has a client that can open such a message.

A conversation is sealed from the moment a statement of the other person holds. **There is no way
back.** Once a statement of someone held, or once a sealed message of the two was seen and opened,
this device remembers it for that person on that server, and writes nothing to them in the clear
again: not when the server stops listing the statement, not when it stops listing the feature, not
when it says that they left and came back. If the server then refuses a sealed message, it is not
sent. There is no question asked and no button to send it anyway.

What is remembered:

- Two things: the person, and the conversation. Its id is a hash, so of a conversation whose other
  person a server leaves out nothing shows that it is one. A server that then calls it a channel
  would have it written in like a channel. By its own id it is known whatever else is said.
- It is kept on the device: by the web client in its storage (`schatter.sealed.{server id}` and
  `schatter.sealed-talks.{server id}`), by the native client in `sealed-dms` beside its settings, by
  the Android app in its files. It holds the first 16 digits of the ids. What was kept before the
  conversations were, people alone, counts as it did, and gets its conversations the first time the
  server lists the people. Another window of the same browser is asked before somebody counts as not
  remembered. Removing a server from the list does not remove it: the list is the
  person's, but a server that was joined again would otherwise get a fresh chance.
- It has an end that leads the safe way: 4096 people a server. Past that nobody is added, and
  **everyone** on that server counts as remembered. Conversations end too, at 16 384 in the Rust
  programs, which may have several identities, and at 4096 in a browser. Past that the channels of
  that server do not count as conversations, or none could be written in any more; see §8.
- A device that is new, or whose storage was cleared, knows nothing yet and learns it again from the
  statement or from the history, which it reads when the conversation is opened.

**One question decides.** What is written goes out by the answer to *whose conversation is this?*:
nobody's (it is a channel), this person's, or *in doubt*, when the id is remembered and the server
does not say with whom. In doubt nothing goes out, and an error says why. The head of the
conversation, the marks and what is sent ask the same question, and so does what comes in: what a
server calls a channel is taken for one only where the answer is a channel. Whose a conversation is
stays known for as long as the program runs or the page is open, over a lost connection too. A server
does not list conversations nobody has written in, so without that the first message after a
reconnect would go into one that nobody knows. Last, whatever leaves the connection is looked at once
more, however it was made: a message, an edit or an ephemeral message that is not sealed does not go
into a conversation that is.

Whoever opens a conversation knows whose it is from that moment, whatever the server answers with. As
many are known at once as a client keeps, 10 000 on a server in the Rust programs and 20 000 in the
web client, until it is started again. Past that another one is not opened, and the client says so.

What a server can do about this: from the very beginning keep someone's statement to itself. Two
people who never saw a sealed message of each other then write in the clear, and each sees that in
the head of the conversation: *not encrypted*. That the reason given is right ("their app cannot do
it yet") is the server's word, and the interface says no more than it knows.

Someone who goes back to a client from before this, or uses one beside a new one, sees base64
instead of text. That is the price of not falling back.

## 7. What is shown

- In the head of the conversation: *Encrypted*, or *Not encrypted*, with the reason in its tooltip
  and at the beginning of the conversation. A click opens the other person's card, which has the
  start of their key and all of it. Comparing it over another way (reading it out on the phone) is
  what makes sure that the other one is who they say they are; nothing else has to be compared,
  since the id is the key.
- A message that came in the clear into a conversation that is encrypted says so, whether it is an
  old one or a new one: *not encrypted*.
- A message that does not open says that, and never shows what came instead of it. So does one whose
  `meta` does not read but has `enc` in it somewhere, also in escapes: it is no text to be shown as
  one that was sent in the clear.
- In a browser, and only there, the start of the conversation says that the page itself comes from
  the server, and that the app protects better against its operator. In the desktop app, the native
  client and on Android the program does not come from there.
- Quotes of what was answered, notifications, the list behind the bell, copying, editing and
  Android's background service all have the opened text. In the Rust programs the core opens it
  before they see it.

## 8. What it does not do

- **No forward secrecy.** The key is always the same one. Whoever gets one of the two identity keys,
  now or in ten years, reads everything the two ever wrote that they have a copy of: from the
  server's database, a backup, a recording. The identity is worth protecting accordingly
  ([Identity files](../ARCHITECTURE.md#identity-files)).
- **No way out after a theft.** A stolen key stays able to read. The remedy is a new identity.
- **Metadata stays visible** to the server: who has a conversation with whom, who wrote when, which
  of nine sizes a message has and how large a file is to 16 kB, which message is answered or edited,
  reactions with their emoji, how far each has read, and who has a client that can do this.
- **Not against a future quantum computer.** X25519 is classical. Someone who records today can read
  once there is one. (On its way the text is inside TLS with a hybrid exchange; the server's copy is
  not.)
- **Not against the page.** In a browser the client comes from the server. An operator who wants to
  read can serve another one, to one person, once. The apps carry their own.
- **Pokes** and a poke's line of text are not sealed, nor are names, pictures and anything in a
  channel. A game at a table that belongs to a conversation is passed on in the clear.
- **Not against the device.** What is opened is shown, notified (a system keeps notifications) and
  copied like any text, and a few words of it are kept on the device for the list behind the bell.
- **Not past the end of what is remembered.** A server that makes someone have more conversations
  than are kept (§6) could, once the program was started again, call one that is not among them a
  channel, with a name of its choice. What is remembered already stays so.
- It cannot be denied: every message carries its author's signature, as everywhere in Schatter.

Group keys, forward secrecy and voice are step 4 of the roadmap (MLS). Conversations can move there
as `enc: 2`: the statement says which form someone reads, and what was remembered here keeps them
from falling back meanwhile.

## 9. The server's part

It never sees a text and holds no key. It takes `enc` only in conversations and refuses it in
channels; only `re` may stand beside it; `content` must be base64 in its one spelling and decode to
exactly one of the nine sizes. The bytes as they are count against the budgets. A statement is
checked like everything signed, must be newer than the one there is and not from the future, and has
a budget of its own, three and then one a minute, because everyone is told. Not that of the profile:
a client makes its statement by itself as it joins, and would take from what the person then does to
their name and picture. A client whose clock is more than ten minutes ahead is refused, and states it
once more under the earliest time that counts: the time only says which of two statements is the
newer, and without one the other person would read for good that this one has no client that can.

It cannot check what is inside: that a text has at most 4000 characters, that a bot's commands are
commands. Whoever seals and whoever opens it does ([Clients are not trusted](../ARCHITECTURE.md#clients-are-not-trusted)
holds for the other person's client as well).
