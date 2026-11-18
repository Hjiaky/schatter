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

## Components

```
            browser / desktop client (client/, Svelte + TypeScript)
              │  WebSocket, JSON (signalling, text, presence)
              │  WebRTC, Opus over SRTP on one UDP port (voice)
              ▼
  ┌──────────────────────────── schatter (server/, Rust) ──────────────────┐
  │ web.rs    embedded client, /ws upgrade, /api/info                      │
  │ desktop.rs  desktop app packages from data/desktop (scanned at start)  │
  │ ws.rs     handshake, request dispatch, permissions, rate limits        │
  │ app.rs    sessions, presence, voice membership, broadcast              │
  │ voice.rs  SFU: forwards Opus packets between participants (str0m)      │
  │ db.rs     SQLite: members, channels, messages, invites                 │
  │ tls.rs    built-in HTTPS: ACME, own or self-signed certificates        │
  │ auth.rs   keys, signatures, the exact byte strings that get signed     │
  └────────────────────────────────────────────────────────────────────────┘
```

The client holds the user's key, a list of servers, and one connection per
server. All servers are connected at once; one identity spans them. How it
looks (the mark, the design rules, tokens, themes, and the checks that hold
them) is in [`docs/design/identity.md`](design/identity.md).

## Protocol v1

JSON text frames over a WebSocket at `/ws`; every frame is an object tagged by
`t`. The authoritative definition is [`server/src/proto.rs`](../server/src/proto.rs).

### Handshake

```
client                                   server
  hello {nonce: Nc}              ─────▶
                                 ◀─────  challenge {server{id,name,open}, nonce: Ns, sig}
  auth {user, sig, name, host,   ─────▶
        invite?, claim?}
                                 ◀─────  ready {me, server, channels, members, voice}
                                          or error {code, message}
```

- `challenge.sig` is the server's signature over
  `schatter-server-v1\n{Nc}\n{Ns}`. The client verifies it and pins the server
  id for that address (trust on first use); a changed id is refused.
- `auth.sig` is the user's signature over
  `schatter-auth-v1\n{server_id}\n{host}\n{Ns}`, where `host` is the address the
  client believes it is talking to. With `--public-url` set, the server only
  accepts its own host, so a rogue server cannot relay a login to another one.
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
the text (what it replies to, later its attachments and mentions). It is then
signed as `schatter-msg-v2\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{meta}\n{content}`
and stored and passed on byte for byte, so no rules for canonical JSON are
needed.

The same holds for what happens to a message afterwards. An edit is signed by
the author (`schatter-edit-v1`, same fields) and replaces text and signature;
the earlier text is not kept. A deletion is signed by whoever deletes
(`schatter-del-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}`) and leaves a
tombstone, so the id stays taken and the original cannot be replayed. A
reaction is signed by the reactor
(`schatter-react-v1\n{server_id}\n{channel_id}\n{msg_id}\n{ts}\n{+|-}\n{emoji}`).
A server can still withhold any of these or show an older signed state; it
cannot invent one.

Formatting (bold, italic, code, quotes, spoilers) is a matter of display only:
the client parses the text into a tree and renders elements, never HTML.

### Actions

Whatever changes the server itself — creating a channel, an invite, a role,
leaving — is stated the same way: an `act` frame with a compact JSON string
signed as `schatter-act-v1\n{server_id}\n{act_id}\n{ts}\n{act}`. The server
checks the signature and the actor's authority and writes the action to an
audit log in the same transaction as its effect. The log can therefore be
verified by every admin and cannot attribute an action to someone who did not
take it.

### Who may see what

Authority is a fixed ladder (owner, admin, moderator, member) and one rule: act
only on someone below you. Audience is per channel: for each thing one can do
there (view, send, react, speak, …) either the default applies or a list names
exactly who may, by person, by group or by role. Lists only allow; there is no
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

### Versions

The schema version lives in SQLite's `user_version`; migrations only ever add,
so the previous binary still starts on a migrated database. A server lists its
capabilities in `features` (in `/api/info` and the handshake) and a client
offers only what is listed, because one client talks to servers of many
versions.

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

Trust: whoever runs a server can hand its visitors any program under that
name. In the browser a server can only touch its own page; the app holds the
user's identity key for every server. So the browser client offers the
download only from the server whose page it was loaded from, the app's notice
("Version x of the app is available from <host>") names the host of the
server that offers the version (never the name the server gives itself), and the app never downloads or installs by itself. A `desktop` field
with a foreign or malformed `url`, or a version that is not `n.n.n`, is
ignored. The Windows installer is unsigned until there is a certificate.

### Desktop shell

`desktop/` is an Electron shell around the same client build. It serves the
files from `app://schatter/` (with the server's CSP) and runs the page with
`nodeIntegration` off, `contextIsolation` on and the sandbox on. The page's
only way out is `window.schatterDesktop`: `version`, `setVoiceState`,
`setUnread`, `setKeys`, `notify`, `onKey`, `onOpen`. Main treats every
argument as untrusted: states and keys are checked against fixed sets, text is
cut short, and only `app://schatter` gets the microphone, screen capture,
notification, full screen and clipboard-write permissions. Other links open
in the system browser. Details: `docs/design/desktop.md`.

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
WebAssembly is not to be had the gate goes by loudness alone, and where the
browser has no AudioWorklet the microphone is sent as it is.

The server is a selective forwarding unit. It does not decode, mix or buffer
audio; each RTP packet is forwarded on arrival, so the server adds one network
hop of latency and almost no CPU. It is ICE-lite with host candidates on a
single UDP socket, which means no STUN/TURN infrastructure and exactly one
port to open. Behind NAT, set `--voice-ip` to the public address.

Loss concealment, jitter buffering, echo cancellation and noise suppression
happen in the clients (Opus in-band FEC and DTX are enabled).

### Screen sharing

A screen share is two more tracks on the sharer's existing voice connection:
video (VP8 or H.264, the sharer's choice) and, where the browser can capture
it, the screen's audio in stereo. The server forwards them like voice, with
these differences:

- **Opt-in.** Video is only sent to participants who asked to watch
  (`screen_watch`). Server bandwidth is bitrate × viewers, not × channel size.
  A watch ends with the share: the next share of the same person starts with
  no viewers.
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
  everyone seeing a picture.

Negotiation stays server-driven: `screen_start` makes the server offer empty
slots, which the client fills with its capture. Which codec is sent follows
the order of the codecs in that offer, so the client puts its choice first
before it applies the offer; what its answer lists does not decide it.

The person sharing says what it is. *Text and code* stays sharp and gives up
frames when the connection is tight; *games and video* stay smooth (60 fps
unless changed) and give up sharpness, with half as much bitrate again. The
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

## Roles

`owner` > `admin` > `member`. Admins manage channels and invites; the owner
also renames the server and appoints admins. Fine-grained, per-channel
permissions are **planned**.

## Security notes

- The server speaks HTTPS itself (TLS 1.3, certificate via ACME, your own, or
  self-signed) or sits behind a proxy that does. See [Encryption](#encryption).
- Voice is encrypted hop by hop (DTLS-SRTP). The server can technically hear
  it, like every SFU without end-to-end encryption. Messages are stored in
  plain text on the server.
- The web client keeps the private key in browser storage, guarded by a
  strict content security policy (scripts only from the server binary; the
  one addition is `wasm-unsafe-eval`, which lets the page compile the
  WebAssembly of the voice gate and does not allow `eval`). A
  server operator serving a modified client could still steal keys of people
  who use *that* web client; the **planned** desktop app removes this by not
  loading code from servers at all.
- No cookies and no ambient credentials exist, so the WebSocket endpoint
  needs no origin checks: a connection is worth exactly the key that signed
  its handshake.

### Abuse resistance

The server is on the open internet; members are invited but not trusted.

- **Connections.** Capped in total and per client address before any
  request is read. Request headers must arrive within 10 seconds, TLS
  handshakes within 10, and a connection the client sends nothing on is
  closed after 60. HTTP/1.1 only.
- **Requests.** Every connection has a request budget; when it is used up
  the server stops reading from it, so a flood backs up into the sender's own
  buffers. Stricter budgets apply to what is stored or fans out to everyone:
  messages, renames, voice joins. A user may hold at most 8 connections.
- **Memory.** Unsent data per connection is capped at 8 MB; a client that
  does not read what it is sent is disconnected.
- **Voice.** Upstream media is capped per track (voice 640 kbit/s, screen
  video `--screen-max-mbit`), because everything a participant sends is
  multiplied by the number of listeners. Unauthenticated UDP packets are
  never answered, so the voice port cannot be used to reflect traffic. The
  engine contains its own failures: an internal error disconnects voice
  sessions (clients rejoin) instead of leaving voice dead.
- **Storage.** The data directory is created private to the server's user,
  the database file is owner-only. It contains the server's private key.

Known gaps, in the order they should be closed:

1. Members can be timed out, kicked and banned, and invites listed and
   revoked. A ban holds a key, and keys are free: what keeps someone out is
   that a new key needs a new invite, which is why the server records which
   invite each member came through. A ban can also refuse the person's
   network address for a day (kept in memory only).
2. On `--open` servers that gate does not exist. New identities are
   throttled there (three per address per hour, `--max-joins-per-hour` in
   total), which slows a flood and does not stop a patient one. An unlimited
   invite link in the wild has the same weakness until it is revoked.
3. A UDP flood at the voice port degrades voice for everyone; the engine is
   a single task. This is inherent to any UDP service without upstream
   filtering, but per-source limits would raise the bar.
4. The server key and all messages are in the database in plain text; a
   backup is as sensitive as the server.

## Encryption

What protects what today, and against whom:

| | In transit | From the server operator | From a future quantum computer |
|---|---|---|---|
| Text, login, presence | TLS 1.3 | no — stored in plain text | yes, for recorded traffic: hybrid X25519MLKEM768 key exchange |
| Voice and screen shares | DTLS-SRTP, always | no — the SFU could decrypt | no — classical key exchange |
| Who said what | Ed25519 signatures | yes — cannot be forged | no — signatures could be forged once such a computer exists |

Notes:

- The post-quantum key exchange applies when the client offers it; current
  browsers do. The certificate itself uses classical signatures, as on the
  whole web, so a quantum attacker could impersonate a server in real time
  but not read what was recorded earlier.
- A certificate authority is a third party, tolerated because browsers demand
  it. It never sees traffic. The planned desktop app verifies the server key
  directly and needs no authority at all.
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

1. **Now — the vertical slice.** Identity, multi-server client, invites,
   text channels with history, drop-in voice, screen sharing, roles,
   built-in HTTPS.
2. **Everyday completeness.** Message edit/delete/replies/reactions, file and
   image upload, mentions and notifications, direct messages, per-channel
   permissions, moderation (kick/ban), camera video, simulcast for screen
   shares.
3. **Desktop and mobile apps.** Tauri shell around the same client: global
   push-to-talk hotkeys, OS keychain for the identity key, no code loaded from
   servers, server keys verified directly instead of via certificate
   authorities.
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
