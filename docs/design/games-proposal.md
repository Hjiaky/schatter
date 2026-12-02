# Design: mini games (proposal)

Status: **built.** The relay, the game host in both clients, pool and Schrottdrift are on
`main`; how they work now is in `docs/ARCHITECTURE.md` → "Tables" and "The native client". This
is the proposal of 2026-11-24, written against commit `7bc3edd`, kept for its reasons: every
statement about this repository names the file and line it was checked against at that commit
(the lines have moved since); every statement about a library names where it was checked; what
could not be checked says so.

> **The first step, with the relay** (first on the branch `pool-poc`). The owner decided (§9): the
> relay may be built, switchable at run time by the owner or an admin and kept off by the
> operator's flag; games ship with the client only; werewolf is still open. What exists:
>
> - `games/pool`: eight-ball for two, simplified (rules in and out in `games/pool/README.md`),
>   physics in integers, a 30 kB module with no floats, built by `games/pool/build.sh`; two
>   builds from nothing give the same bytes (rustc 1.97.0).
> - `native/crates/game`: the host on wasmi 2.0.2 (`libm` 0.2.15 → 0.2.16, `libc` unchanged),
>   on a thread of its own, with the ends of §5.4 (one difference: running out of fuel once
>   stops the game, not twice). The interface as built is in `native/crates/game/src/lib.rs`;
>   `seats(…)`, `commit` and `reveal` of R.4 are not in it yet.
> - `proto::game_payload`, the string of R.3; the host signs and checks every game message.
> - **The relay** in the server (§4.4, R.1, with the differences listed under "As built" there),
>   off on a new server, switched by a signed action `{"k":"tables","on":…}` of the owner or an
>   admin, kept off by `--no-tables`; tested by breaking it in `server/tests/protocol.rs`.
> - The table frames in `core/` (`wire.rs`, and the session keeps which tables it sits at),
>   tested against a server that lies about tables, floods them and sends frames for tables
>   never joined.
> - In the native client: invitations as messages carrying `meta.game` (§7.1), joining from the
>   channel (Ctrl+Shift+O invites, Ctrl+Shift+G joins), the game started with the seats the
>   server named and the person's identity, a plain line where the game button would be when
>   tables are off; hot-seat at one window (Ctrl+Shift+P) stays. `native/tests/e2e.rs` plays
>   the program against the core with the same host and module over a real server, with the
>   same hash after every shot, and switches tables off mid-game.
> - In the web client (step 2 of §8.2): the same module, copied into `client/src/lib/game` by
>   `games/pool/build.sh` (whose `--check` compares the copies), run in a dedicated worker on the
>   browser's engine with the six imports in TypeScript; the shape list on a 2D canvas, the
>   sounds made as the native host makes them, the table frames in `protocol.ts`, the identity
>   kept on the page (the worker never has it). A browser has no fuel: a worker not heard from
>   for 3 s is ended. Owners and admins switch tables from the server settings or the games bar.
>   `client/scripts/game.check.mjs` holds Node's hashes to wasmi's, `e2e/smoke.mjs` plays three
>   browsers at one table, and `native/interop.mjs` the browser against the program, with the
>   same hash after every shot.
>
> Measured: wasmi takes about 130 000 units of fuel for the dearest millisecond of a break
> (about 50 µs in a release build, at some 0.4 ns a unit of pool's code); a call may take 20
> million (some 8 ms of pool's code, 25 ms of a tight loop, in a release build). The native
> release binary grew by 1.9 MB (31.9 → 33.9 MB), more than §5.2 expected.
>
> Not there: watchers who come late and catching up from a log (§7.4: a gap in a sender's
> numbers stops the game, and so does a lost connection), a clock per turn, the
> commit-and-reveal helper, posting the result (§7.5). (The native client's switch for tables,
> missing at first, is in its server settings now.)

## 0. In short

People who share a server should be able to play a small game together, the way ICQ and MSN
Messenger let two people play from inside a conversation: a game for two that runs in real time
(pool) and a hidden-role game for a group (werewolf). The server must not learn any game. Games
are add-ons, not part of a client, and the first client to run them is the native one.

**Recommendation**

1. **A game is a WebAssembly module** with a small, fixed interface (in the spirit of the WASM-4
   fantasy console): it draws with a short list of shapes, gets pointer and key input, and
   exchanges opaque messages with the other players. The native client runs it with **wasmi**, a
   small interpreter in pure Rust; a browser later runs the same bytes with its own engine. A
   module cannot reach files, the network, the microphone or the identity key, because it is
   given no way to.
2. **Game messages travel through one small, generic relay in the server**: a *table* is a set of
   sessions bound to a channel; a member at a table sends opaque bytes, and the server passes
   them to everyone else at that table, in one order, without storing them, on a budget. The
   server knows nothing about games; the relay is about 300 lines and a feature tag (`table`)
   that an operator can switch off. No peer-to-peer: it would show every player's IP address to
   the others and needs STUN or TURN run by someone.
3. **Fair play comes from lockstep and signatures, not from a referee.** Every client runs the
   same module on the same messages and computes the same game; every message is signed by its
   author's identity key, so a game is a log anyone at the table can check afterwards. Pool sends
   only the shots (a few bytes every few seconds), not positions at 60 Hz. Werewolf uses a
   narrator, as the party game does, with the deal committed at the start and revealed at the
   end. A friend can still cheat a friend in ways no protocol prevents (an aiming aid, a narrator
   who peeks), and the design stops there on purpose.
4. **The first step** is pool for two in the native client: the relay, the table frames in
   `core/`, a game host crate in `native/` on wasmi, and pool itself built into the client as a
   `.wasm` file. Roughly 2500 to 3500 lines with tests, one new dependency in `native/` (wasmi,
   with four small crates of its own), nothing in `client/`.

**What the owner has to decide first** (all in [§9](#9-decisions-for-the-owner)):

- Whether the server may have the generic relay (recommended), or games must make do with what
  exists (messages, which are stored for good and show as lines of text).
- Whether only games that ship with the client run at first (recommended), or modules anyone
  posts, from the first version.
- For werewolf, whether a narrator people trust is enough (recommended), or the deal has to be
  secret from everyone, which costs a cryptographic protocol several times the size of the game.

---

## 1. Intent

The owner, in their words, lightly cleaned:

> For the Rust client, and also the other clients, I thought about maybe having, like ICQ in the
> past, mini games — pool, or maybe werewolf. I don't want to clutter the server code. So this
> might be a different p2p layer without our server, or just a simple relay. The mini games
> should live as client add-ons or something. For now maybe only the Rust client. Keep other
> clients in mind.

Fixed points taken from that:

1. Small games between people who are in a server together. Two examples to design against:
   pool (two players, real-time physics, turns) and werewolf (five to fifteen players, hidden
   roles, secret night actions, public votes).
2. No game logic in the server: either nothing new there, or one small relay that knows nothing
   about games.
3. Games are add-ons to a client, not part of it.
4. First only `native/` (GPUI on `core/`); nothing may shut out the web client (`client/`), the
   Electron shell (`desktop/`, the same page) or a later mobile client.

## 2. Goals, non-goals, anti-goals

**Goals**

- Invite someone, a conversation or a channel to a game; others join as players or watch.
- A game runs beside voice: talk in the voice channel, play in a panel of the window.
- The same game file runs in every client that supports games, and they agree on what happened.
- A client without games shows a line of text that makes sense.

**Non-goals** (not now; nothing here prevents them)

- Fast real-time games where milliseconds matter (air hockey, shooters). See §4.6.
- Games across servers (federation), games over a mesh.
- A store, ratings, rankings, saved games.
- Sound from a game beyond the host's few (§7.3).

**Anti-goals** (would make it a failure even if it works)

- Rules of any game in the server, or a server that has to change for a new game.
- A game that can read a file, open a connection, hear the microphone, see the screen, or sign
  anything as the person outside the game.
- A player's network address shown to another player.
- Code from someone else that runs without the person being asked, or that changes after they
  were asked.
- A game channel that becomes a way to flood a member or the server.

## 3. What exists that bears on this

Checked in the code; these decide most of what follows.

| What | Where | Why it matters |
|---|---|---|
| Every frame a member sends draws on one request budget: 60 at once, 30 a second, shared by their connections | `server/src/budget.rs:105` | A game that sends 60 updates a second over the WebSocket uses up all of a member's requests, chat included. |
| Every request waits for the member's place in line and then the server's one turn | `server/src/ws.rs:590-592` | Whatever a relay passes on goes through the same line as everything else (Known gap 12). |
| Messages: 8 at once, 2 a second | `server/src/budget.rs:116` | Fine for moves of a turn game, not for anything faster. |
| A message is stored for good and counts against the daily text allowance (5000 kB unless set), each row as 250 bytes on top of what is in it | `server/src/ws.rs:2398-2417`, `server/src/proto.rs:69`, `server/src/config.rs:117` | Game moves as messages fill the database and the history. |
| A message must have text unless it carries files | `server/src/ws.rs:2636-2638` | A move sent as a message is a visible line in every client. |
| `meta` is a JSON object on one line, at most 4096 bytes; keys the server does not know are passed on untouched | `server/src/ws.rs:2760-2808`, `server/src/proto.rs:17` | An invitation can carry `{"game": …}` today with no change to the server (and Known gap 16 is why: if `meta` keys are ever listed, `game` must be on the list). |
| Messages go only to text channels and conversations; voice channels have no text | `server/src/ws.rs:630-640` | A game started beside voice has to be announced in a text channel or a conversation. |
| A conversation is a channel of exactly two; only they may view it | `server/src/app.rs:735-740` | A table bound to a conversation is a private table for two, with no new rule. |
| Opening a new conversation: 5, then one every two minutes | `server/src/budget.rs:131` | A narrator cannot open conversations with ten players at once. |
| No files in conversations | `server/src/ws.rs:2423-2428` | A game file cannot be handed over in a conversation. |
| Files are stored under their SHA-256, named in the author's signed `meta`; 25 MB each unless set | `docs/design/files.md` §5.1, `server/src/config.rs:104` | A game file posted in a channel is pinned to its bytes by the poster's signature. |
| Voice: str0m 0.25 with ICE-lite on one UDP port. str0m supports data channels (SCTP) | `server/Cargo.toml:36`; str0m 0.25.0 `src/lib.rs:1007-1016`, `src/sctp/` | Data channels through the server are possible in principle. |
| … but the server only takes one audio line from a client and drops every other event, data channels included | `server/src/voice.rs:1224-1233`, `:1296` | Nothing carries data over voice today. |
| A voice connection exists only inside a voice channel | `server/src/ws.rs:1206` | Data over voice would tie games to being in voice. |
| No frame exists that carries something to others without storing it, except media | `server/src/proto.rs:531-760` | There is no ephemeral path to reuse. |
| A server lists what it can do in `features`; clients offer only what is listed | `server/src/proto.rs:30-36`, `docs/ARCHITECTURE.md` "Versions" | A relay ships as one more tag. |
| Unsent data per connection is capped at 8 MB; past 1 MB nothing more is sent that was asked for | `server/src/app.rs:33`, `server/src/ws.rs:91` | The relay has to respect a reader that does not read. |
| The core skips frames it does not know; the web client ignores them | `core/src/wire.rs:873-876`, `client/src/lib/server.svelte.ts:860` | Table frames break no client that does not know them. |
| The core's identity signs any string it is handed | `core/src/identity.rs:80` | A game must never get near this; the host signs game messages under a prefix of its own. |
| The page's CSP: scripts only from the server's binary, plus `wasm-unsafe-eval`; no `worker-src`, so workers fall back to `'self'` | `server/src/web.rs:29-36` | A browser can already compile a game module; a worker that runs it must be a file of the client build, not a `blob:`. |
| GPUI 0.2.2 can panic when a picture leaves its atlas too soon; the native client works around it by keeping replaced pictures a few frames | `docs/ARCHITECTURE.md:388-391`, `native/RELEASE.md` "Known to be wrong" | A game that hands over a new picture 60 times a second walks into that panic; one that hands over shapes does not. |
| GPUI 0.2.2 draws shapes directly: `canvas`, `paint_quad`, `paint_path`, `PathBuilder`, `request_animation_frame` | gpui 0.2.2 `src/elements/canvas.rs:10`, `src/window.rs:1654, 2839, 2860`, `src/path_builder.rs:25` | A list of shapes is cheap to draw in the native client. |
| `native/` has its own lockfile; `libc` must stay at 0.2.183 | `native/README.md` "This is its own workspace", `native/Cargo.lock:3880` | Rules out some runtimes (§5.2). |
| The native client names its threads and queues and their ends | `docs/ARCHITECTURE.md:409-413` | A game adds one thread and two bounded queues, which that list must then name. |

## 4. Transport: how the players' clients talk

### 4.1 What a game needs

| | Pool, lockstep (§6.2) | Werewolf (§6.3) | A fast real-time game |
|---|---|---|---|
| Messages | one per shot, every 5 to 30 s; optional aim preview at 5 a second | a few per player per phase | 20 to 60 a second per player |
| Size | tens of bytes | up to a few hundred bytes | tens of bytes |
| Latency that matters | ~200 ms is fine | seconds are fine | under 50 ms |
| Private messages | none | narrator to each player and back | none |
| Must be stored | no | no | no |

The important line is the first: with lockstep, pool does not need 60 Hz at all. It needs a
reliable, ordered channel for small messages, and so does werewolf.

### 4.2 The options

| | Nothing new: messages | Data channels on the voice server | Generic relay in the server (**recommended**) | Peer to peer (WebRTC) | Through a member |
|---|---|---|---|---|---|
| Server change | none | SCTP per peer, forwarding, budgets in the voice engine (~500 lines, my estimate) | ~300 lines, one feature tag | none, or a STUN responder | none in the server; a relay program for members |
| Players' IP addresses | hidden | hidden | hidden | **every player sees every other's** | the member who relays sees them |
| Works through NAT without third parties | yes | yes | yes | no: needs STUN/TURN, which "nothing phones home" rules out unless the server provides it | only if the relaying member is reachable |
| Works in a browser | yes | yes | yes | only with a reachable candidate; browsers hide host addresses behind mDNS names (not checked here) | needs WebRTC or WebSocket to the member |
| Stored | **for good**, in history | no | no | no | no |
| Budget | messages 2/s, daily text | to be built in the engine | its own (§4.4) | none, which is the trouble | none |
| Needs to be in voice | no | **yes** | no | no | no |
| Order of messages | the server's `seq`, one for all | per channel | one order per table | none shared; each pair has its own | the relay's |
| Latency | TCP, two hops, turn line | UDP, two hops, can be unordered | TCP, two hops, turn line | one hop | two hops |
| What clients without games see | every move as a line of text | nothing | nothing | nothing | nothing |
| Fits | invitations, results, slow turn games | fast real-time games, later | pool, werewolf, any turn game | — | scatter mode, later |

### 4.3 Why not the others

**Messages** can carry everything a turn game needs, and the invitation and the result should be
messages (§7). As the channel for moves they are wrong: each move is stored for good, uses up the
daily allowance (a pool game of 60 shots is about 60 × (250 + ~300) bytes, 33 kB, harmless; a
werewolf night with fifteen players is many more rows), must have text and so shows as a line in
every client (`server/src/ws.rs:2636`), and private messages need conversations, which a narrator
cannot open fast enough (`server/src/budget.rs:131`). Werewolf with a human narrator who types
works today without any add-on, which is worth saying but is not the feature.

**Data channels on the voice server** are the right tool for a game that needs UDP and can lose
packets, and str0m has them. But a data channel exists only on a voice connection, and a voice
connection only inside a voice channel (`server/src/ws.rs:1206`): pool in a conversation would
need a call. The voice engine is a single task that already carries every call (Known gaps 3 and
13); game traffic there competes with voice. The server today takes one audio line and drops
every other event (`server/src/voice.rs:1224-1233, 1296`); forwarding data among table members,
with budgets, inside the engine is more code than the relay and in a more delicate place. Keep it
for when a fast game is wanted (§4.6).

**Peer to peer** breaks two things the architecture holds on purpose: nobody's IP address is shown
to other members (the reason screen sharing goes through the server, `docs/ARCHITECTURE.md:291-295`)
and no STUN or TURN service run by someone else (principle 5). Without STUN two clients behind NAT
on different networks do not find each other. The server could answer STUN on its UDP port, but
then it has done work for games after all, and the addresses are still shown. It also gives no
order shared by everyone, which lockstep needs (§6.1). The planned "direct mode for small
audiences" for screen shares (`docs/ARCHITECTURE.md:295`) would face the same questions; if it is
ever built, games could ask again.

**Through a member** is scatter mode's layer 2 ("Member relays", `docs/ARCHITECTURE.md:771-773`),
which does not exist. When it does, it should carry whatever the server carries, tables included;
games should not be the reason to build it.

### 4.4 The relay: the smallest honest version

A **table** is a set of sessions, at most one per member, bound to one channel. It lives in the
server's memory only. Three requests, two answers:

| Frame | Fields | What the server does |
|---|---|---|
| `table_join` → | `id`, `channel` | If no table `id` exists, makes it, bound to `channel`. If it exists, `channel` must be the one it is bound to. The member must be allowed to view that channel, now. Joining again from another connection of the same member moves the seat there (as voice does with `moved`). Joining a table one is at already changes nothing and tells nobody. |
| `table_leave` → | `id` | Leaves. Not at the table: nothing happens, nobody is told. The last one out ends the table. |
| `table_send` → | `id`, `data` | `data` is base64 of at most 4096 bytes. Passed on to everyone else at the table, never stored. |
| ← `table` | `id`, `channel`, `users` | To everyone at the table when who sits there changes, and to whoever joins. |
| ← `table_data` | `id`, `from`, `data` | `from` is set by the server from the connection, never taken from the client. |

`id` is chosen by whoever makes the table (`valid_id`, as message ids). Nothing else is in a
frame; whatever a game needs beyond this (seats, turns, who is the narrator) is in `data`.

How each rule of "Clients are not trusted" (`docs/ARCHITECTURE.md` → "Clients are not trusted")
applies:

1. **Every field checked.** `id` by `valid_id`; `channel` must exist and be viewable; `data` must
   be base64 and decode to at most 4096 bytes.
2. **Everything has an end.** At most 16 people at a table. A member at most at 4 tables. At most
   1024 tables on a server (they are cheap, but a number is an end). A frame is far below the
   server's 354 kB.
3. **Authority at every request.** `table_join` and `table_send` both look up, at that moment,
   whether the member may still view the table's channel (`App::allowed`, the one function that
   decides). When what someone may see changes and the server sends `ready` again, it also takes
   them off tables they can no longer see. A member removed from the server has their connections
   closed, which takes them off every table. A member who is timed out may read but not take
   part (`active(me)` in `ws.rs`), so `table_send` refuses them.
4. **A budget, the member's.** A new bucket `tables` in `budget.rs`: 20 frames at once, 10 a
   second, and a second bucket counting decoded bytes, 32 kB at once, 8 kB a second. What goes
   out is that times the people at the table, at most 15, so one member can make the server send
   at most about 120 kB/s to a table. Both are shared by the member's connections and kept across
   reconnects, as every budget is. `table_send` still counts against `requests` as well.
5. **What changes nothing tells nobody.** Joining twice, leaving a table one is not at, a table
   that does not exist: no frame to anyone else, nothing logged.
6. **No input ends the server.** No indexing, `unwrap` or unchecked arithmetic on any field; the
   base64 is decoded with a length check first.
7. **What is passed on, an honest client can take.** `from` is the server's, `data` is opaque
   bytes the receiving core treats as hostile anyway (§5.4). `table_data` is not put in the
   outbox of a connection that has more than 1 MB unread (the line `ws.rs` already draws for
   things one asked for): the game notices a gap in its numbering and catches up from the others
   (§7.4), which is better than pushing a slow phone off the server.
8. **Refusals say little.** A table bound to a channel one may not view, a table bound to another
   channel, and a table that does not exist are refused in the same words.
9. **Tested by breaking it.** Tests in `server/tests/protocol.rs`: joining a table of a channel one
   cannot see; sending to a table one is not at; data too long, not base64, empty; a seventeenth
   member; a fifth table; flooding past both budgets; joining from two connections; being removed
   from a channel's list while at its table; being timed out; a client that never reads; `from`
   that cannot be set by the client.

**As built** (`server/src/tables.rs`, `ws.rs`), where it differs from the above:

- `table_data` goes to everyone at the table, **the sender included**. Lockstep needs one order
  that every client applies, its own messages among the others (§5.3, §6.1); without the echo
  a sender cannot know where its message fell between two others. A table of 16 then sends 16
  frames, not 15.
- A connection that is no longer at a table is told with `table` and `users` empty: one frame,
  as in R.1, for leaving, being taken off, a seat moved to another connection, and tables being
  switched off. Those still there get the new list; a moved seat tells only the connection it
  moved to, since who sits there did not change.
- Base64 is taken in its one spelling only (padded, no stray bits), so every client reads the
  same bytes from it; anything else is `bad_request`.
- Joining is taking part: a member who is timed out may not join either, and stays at the
  tables they sit at, as a watcher.
- Deleting the channel ends its tables, and closing the connection a seat is on gets that
  member up.
- The switch (§9, question 1): tables are off on a new server; `{"k":"tables","on":…}` by the
  owner or an admin switches them, written to the audit log with the setting; `table` is listed
  in `features` only while they are on, `table_switch` while they can be switched; off ends every
  table at once and refuses `table_join` and `table_send` with `tables_off`. `--no-tables` keeps
  them off whatever the setting says.

What it does not do, deliberately: no private message to one person at the table (a game that
needs one encrypts it for that person and sends it to all, §6.3; the server then cannot read it
and does not need a `to`); no listing of tables (an invitation is a message, §7.1); nothing kept
across a restart (tables are made again by the first one back, with the same `id`).

**Why in the server and not beside it.** A separate relay program would need its own port (against
principle 4, one port number), its own login and its own copy of who may see which channel, which
is the larger part of the work. A feature tag (`table` in `FEATURES`) and a start flag to switch
it off (`--no-tables`, like `--no-uploads`) give the operator the choice without a second program.

**Size.** By comparison with the frames around it in `ws.rs` and `app.rs`: about 40 lines in
`proto.rs`, 150 in `ws.rs`, 100 in `app.rs` for the tables and taking people off them, 5 in
`budget.rs`, and 250 to 300 lines of tests. This is my estimate, not a count.

**The line.** Every relayed frame waits for the server's one turn like any request
(`ws.rs:590-592`). At 10 frames a second per member that adds to Known gap 12 without changing its
nature. A table frame changes nothing in the database and could skip the turn, but then the
check that the sender may still see the channel could race a change of the list; I would keep the
turn until it is measured to matter (§9, question 7).

### 4.5 What the roadmap's later steps favour

| Later step | Relay | Peer to peer | Data channels on voice |
|---|---|---|---|
| End-to-end encryption (MLS, step 4) | `data` is already opaque; a table can be encrypted with keys of the channel's MLS group, and the server keeps passing on bytes it cannot read | needs its own key exchange anyway | same as relay, through SFrame-like framing |
| Federation (step 5) | a table lives on one server; visitors from other servers join it there, as they would a channel | unchanged | unchanged |
| Scatter mode: member relays | a member's relay passes on table frames like any other frame | would be a second network to make work | tied to voice, which mesh links cannot carry (`docs/ARCHITECTURE.md:779-780`) |
| Scatter mode: mesh | lockstep moves are tiny and signed; a pool game could even be played by messages over a slow link | no | no |

The relay is what the later steps would build on; peer to peer is what would be built twice.

### 4.6 A fast real-time game, later

The relay caps a member at 10 frames a second (and the WebSocket is TCP: one lost packet holds up
the ones behind it). A game that needs more is the moment for data channels on the voice server,
unordered and allowed to lose, with a budget in the voice engine like the media budgets
(`server/src/voice.rs:1264-1277`). The game interface below is the same either way; only the
host's transport changes.

## 5. What a game is, physically

### 5.1 The options

| | Built into the client | Native plug-in (`.so`, `.dll`) | A scripting language (Lua, JavaScript) | **WebAssembly module** (recommended) |
|---|---|---|---|---|
| An add-on, not part of the client | no | yes | yes | yes |
| Same file in every client | no: each client writes each game again | no: one per platform, none for a browser | yes, if every client embeds the same interpreter | yes: a browser runs it natively, Rust clients embed a runtime |
| What it can reach | everything | **everything the client can: the identity key, files, network** | what the host exposes, if the interpreter is sandboxed well | only what the host imports into it |
| Ends on memory and CPU | as the client | none | depends on the interpreter | memory limit and fuel (wasmi), a worker that is ended (browser) |
| Deterministic across clients | depends on the code and the compiler | no | depends on the interpreter's number handling | yes, apart from NaN bits, relaxed SIMD, threads and running out of stack (§6.2) |
| Written in | Rust | C, Rust | the script | Rust, C, Zig, AssemblyScript, … |
| Cost here | per game, per client | a loader, and a security disaster | an interpreter in Rust and a second one in the browser that behaves identically | a runtime in Rust clients; browsers have one |

Native plug-ins are how Mumble and TeamSpeak extend their clients, and they run with all the
rights of the client. Here that means the identity key for every server, which is exactly what the
architecture refuses to let even the server's own web page have (`docs/ARCHITECTURE.md:433-435`).
They are not an option for code someone else wrote.

Games built into the client would be the quickest first game, but fail fixed point 3 and make
every client a game studio. WebAssembly keeps the game's code in one file, written once, and keeps
the boundary narrow and the same everywhere. A built-in game is simply a module that ships inside
the client (§5.6).

### 5.2 Which runtime in the native client

Versions and dependencies from the crates.io API on 2026-11-24; source read where noted.

| | wasmi 2.0.2 (**recommended**) | wasmtime 51.0.0 | wasmer 7.5.0 | tinywasm 0.11.0 | wasm3 (crate 0.3.1) |
|---|---|---|---|---|---|
| Kind | interpreter, pure Rust | JIT (Cranelift) | JIT or interpreter backends | interpreter, pure Rust | interpreter in C |
| Licence | MIT/Apache-2.0 | Apache-2.0 WITH LLVM-exception | MIT | MIT OR Apache-2.0 | MIT |
| Compatible with AGPL-3.0-or-later | yes | yes | yes | yes | yes |
| Runtime dependencies | 6: `spin`, `libm`, `wasmparser` 0.228, three of its own (read in its `Cargo.toml`) | 49, among them `libc ^0.2.190`, `rustix`, Cranelift | 39 | 5 | a C build |
| With `native/`'s lockfile | `spin` 0.9.8 is already there; `libm` has to go from 0.2.15 to 0.2.16; no `libc` (checked against `native/Cargo.lock`) | **conflicts**: needs `libc` 0.2.190 or newer, the lockfile must keep 0.2.183 | not checked further | needs Rust 1.98; this machine has 1.97 | last released 2021 |
| Limits a guest | fuel (`Config::consume_fuel`, `Store::set_fuel`; `src/engine/config.rs:366`, `src/store/mod.rs:200`), memory, tables, instances (`StoreLimitsBuilder`, `src/limiter.rs:36-58`) | fuel, epochs, memory | metering middleware | not checked | not checked |
| Determinism | a `deterministic` feature canonicalises NaNs (`wasmi_core` `src/value.rs:605-656`); the `Lazy` compilation mode is documented as not deterministic and must not be used (`src/engine/config.rs:39-51`) | NaN canonicalisation option (not checked here) | not checked | not checked | not checked |
| Audited | twice, versions 0.31 and 0.36–0.38 (its README); 2.x not | extensively fuzzed (not checked here) | not checked | no | no |
| Speed | an interpreter: much slower than a JIT. Enough for a 2D table of 16 balls and a list of shapes; not for software 3D. **Not measured here.** | fast | fast | slower | — |
| Build size | not measured; small (my expectation: well under 1 MB in a release build) | several MB (not measured) | large (not measured) | small | small |

wasmi fits on every line that decides: pure Rust, no `libc`, fuel to stop a game that loops,
determinism as a feature, and audits of earlier versions. wasmtime is ruled out by the lockfile
today; an older wasmtime might fit `libc` 0.2.183, but pinning an old JIT is not a good trade for
games that do not need its speed. Adding wasmi to `native/` means adding it with default features
off plus `std`, then `cargo update -p libm --precise 0.2.16` (never a plain `cargo update`), and
checking that `libc` stayed at 0.2.183.

In a browser the module runs with the browser's own engine, in a dedicated worker whose script is
a file of the client build (the CSP falls back to `'self'` for workers, `server/src/web.rs:34`;
`wasm-unsafe-eval` already lets the page compile modules). A browser has no fuel; the worker gets
a deadline per call and is ended when it misses it.

### 5.3 The boundary: what a game gets

The interface is in the spirit of WASM-4, a fantasy console whose cartridges are WebAssembly
modules with a fixed set of imports (drawing, sound, storage, a trace) and a 64 KB memory with
registers for input and a 160 × 160 framebuffer (wasm4.org documentation, `site/docs/reference/`
in its repository). Two differences: games here draw shapes, not pixels, and they talk to other
players through messages, not shared gamepad state.

**Drawing: a list of shapes, not a pixel buffer.** Each frame the game fills a list, and the host
draws it: in GPUI with `paint_quad` and `paint_path` on a `canvas`, in a browser on a 2D canvas.
The coordinate space is the game's own (say 1000 units wide, the height it declares); the host
scales it to the panel and keeps the aspect.

| Shape | Arguments |
|---|---|
| clear | colour |
| rectangle | x, y, w, h, colour, corner radius, filled or outline width |
| circle | x, y, r, colour, filled or outline width |
| line | x1, y1, x2, y2, width, colour |
| polygon | up to 64 points, colour |
| text | x, y, size, colour, at most 128 characters, from one font the host chooses |

Why not pixels: a buffer handed over every frame becomes a new picture in GPUI's atlas every frame,
which is the path that panics in GPUI 0.2.2 (`docs/ARCHITECTURE.md:388-391`); it also costs the
copy of a whole picture where a pool table is twenty circles. Pictures (a felt texture, cards for
werewolf) can come later as a handful of images a game registers once and then names.

Rendering need not be identical across clients, and will not be (fonts differ); only the game's
state must be (§6.2). The game never reads back what was drawn.

**Input.** Pointer position in the game's units, buttons, wheel; a fixed set of keys (arrows,
space, enter, escape, letters and digits); only while the panel has focus. **No text input** in
the first versions: a game that cannot ask for typed text cannot ask anyone to type their
identity file or anything else (§10). Talking happens in voice and chat, where it belongs.

**Messages.** `send(bytes)`: at most 4096 bytes; the host signs it (§6.1), numbers it, and hands
it to the relay, or refuses when the game is over its rate. Incoming messages are given to the
game only after their signature checked, with the sender's seat, in the order the relay delivered
them, including the game's own (so every client applies the same sequence).

**Time.** The host calls `frame(now_ms)` up to 60 times a second while the panel is visible and
the game said it is animating, otherwise only on input or a message. `now_ms` is for animation
only; a game that lets it into its state breaks lockstep and finds out from the state hashes
(§6.2).

**Randomness.** `random(bytes)` fills local, unpredictable bytes: for keys and commitments.
Shared randomness, which every client must agree on (who breaks, the deal), is made by commit and
reveal among the players (§6.1), never by the host.

**Who is there.** At start and on every change: the seats (identity keys and display names), which
seat is this client or that it watches, the table's id and the module's hash.

**Leaving a trace.** `log(text)`, at most 256 bytes, at most a few a second, shown with `--trace`.
`finish(text)`: the game says it is over and offers a one-line result, which the host offers the
person to post (§7.5).

**What a game can never do**, because nothing gives it a way: read or write files; open a
connection; reach the microphone, the speakers, the camera or the screen; read the chat; sign
with the identity key; learn a member's IP address (the host does not have the others' either);
run while the person has closed it.

### 5.4 Ends on a game

| | End | Enforced by |
|---|---|---|
| Module size | 2 MB | host, before compiling |
| Memory | 16 MB (256 pages), one memory, one instance | wasmi `StoreLimits`; browser: checked before instantiating, the maximum set to 256 pages |
| CPU per call | 20 million units of fuel (some 8 ms of pool's code in a release build); out of fuel once ends the game; imports are paid for in fuel | wasmi fuel; browser: the imports counted in the same units, then a deadline, then the worker is ended |
| Shapes per frame | 10 000 | host |
| Messages out | 10 a second, 4096 bytes each | host, below the relay's own budget |
| Messages in | whatever arrives, at most 4096 bytes each, at most 16 senders; a queue of 256 between the connection and the game, oldest dropped (the game then catches up, §7.4) | core and host |
| Threads | one per running game, one game at a time | native client |
| Features of WebAssembly | no threads, no shared memory, no relaxed SIMD, no memory64; validated before running | wasmi config; browser: a check of the module's sections before compiling (not designed yet) |

A game that fails (a trap, out of fuel, a bad import) ends itself, with a line in the panel. It
does not end the window, the connection or the call: the rule `native/` already follows for
media.

### 5.5 Who signs a move: keeping the game away from the key

The core's identity signs whatever string it is handed (`core/src/identity.rs:80`). If a game
could hand it a string, it could sign a message, an edit or an action in the person's name. So the
game never hands over a string to sign; it hands over bytes to send, and the host signs a string
it builds itself, with its own prefix (`schatter-game-v1`, in `proto/` beside the others), the
server, the table, the module's hash, the sender's number for the message and the SHA-256 of the
bytes (Reference, R.3). No other signed string starts that way, and the bytes are hashed, so no
choice of bytes makes the result read as anything else.

### 5.6 Distribution and trust

**First: games that ship with the client.** Pool (and later werewolf) are built from source in this
repository to `.wasm` and included in the native client's binary. An invitation names the module
by its SHA-256; a client that has a module with that hash can join, one that does not says which
game and version it would need. Nobody is asked to run anyone's code, because the code is the
client's own.

**Later: games anyone posts.** A game file is attached to an ordinary message in a text channel, as
any file (`docs/design/files.md`). The server stores it under its SHA-256, and the hash is in the
poster's signed `meta`, so the server cannot swap the bytes and the poster cannot change them
without it showing. Before a module that is not built in runs for the first time, the client asks:

> **Alex offers a game: "Snooker" (412 kB).** It runs inside Schatter in a closed box: it can draw
> in its panel, see what you click there and talk to the people at its table. It cannot read your
> files, your messages or your key. You have not run this file before. [Run it] [No]

A yes is remembered for that hash only; a new version is a new file and is asked about again.
Conversations take no files (`server/src/ws.rs:2423`), so a game offered in a conversation must
already be known to both, or be posted in a channel first. Handing a module over through the
table itself (in 4 kB pieces) would work and is not needed.

**Signing games by their makers** (a key per publisher, pinned on first run) adds little while the
person can see who offered the file and the box holds; it is listed under "Not built".

**A modified client served by a server.** The architecture already says a server operator can serve
a web client that steals keys (`docs/ARCHITECTURE.md:433-435`). Games change nothing there: a
modified web client could also run a modified game host. In the native client, which loads no
code from servers, game modules are the first code that does arrive from a server, which is why
they run in a box, are pinned by hash in a signature, and need a yes.

## 6. Fair play without a referee

The server does not know the rules, and neither the server nor the other players are trusted.
What each piece gives:

### 6.1 What every game gets from the host

- **One order.** The relay pushes each frame to every outbox while holding the server's turn, so
  every client at a table receives table frames in the same order. Lockstep needs exactly that.
  A server that lies can still send different orders to different people; the state hashes of
  §6.2 find that out.
- **Signatures.** Every message carries its author's signature (R.3). The server cannot forge a
  move, and the numbering per sender shows one that was dropped, repeated or replayed.
- **A log.** Every client keeps the signed messages of the game. After the game, or for someone who
  joins late, the log is the game: replaying it through the module gives the same state, and
  every signature can be checked by anyone at the table.
- **Commit and reveal**, a helper in the host for shared randomness: each player sends the hash of
  a secret, then, once all hashes are in, the secret; the seed is the hash of all secrets in seat
  order. Nobody can choose the outcome alone, and someone who refuses to reveal is visible as
  that.

### 6.2 Pool

**Host-authoritative or lockstep.**

| | The shooter's client decides | **Lockstep** (recommended) |
|---|---|---|
| What travels | the shot and the balls' final positions | the shot only: angle, power, where on the cue ball it is hit, and the cue ball's place when it is in hand |
| A cheating shooter | can send any outcome | cannot: everyone computes the outcome |
| Watchers and late joiners | need the latest state | replay the log |
| Needs determinism | no | yes |

**Determinism.** The WebAssembly design states its nondeterminism: the bits of a NaN, relaxed
SIMD, shared memory with threads, new features, and running out of resources such as the stack
(WebAssembly/design `Nondeterminism.md`). Everything else, floating point included, is exact:
`f64` addition, multiplication, division and square root round the same way in every conforming
engine. So the same module, given the same messages in the same order, computes the same table in
wasmi and in any browser, provided it does not look at NaN bits, uses no relaxed SIMD and no
threads (the host refuses those, §5.4), and does not recurse deeply enough to hit an engine's
stack (bounded loops in the physics avoid that). This is what WASM-4's netplay rests on as well:
its rollback netcode needs every peer's cartridge to compute the same frames
(wasm4 `site/docs/guides/multiplayer.md`).

What remains for the pool module itself: no `now_ms` in its state, no host randomness in its
state, sine and cosine from code compiled into the module (not the host), and it runs the physics
in fixed steps. Fixed-point arithmetic is not needed for WebAssembly; it would be for a game
compiled natively per platform. For a first game I would still write the physics in integers
(positions in micrometres, 1 ms steps): it removes the last doubt, costs little, and makes a state
hash trivial.

**Desync is found, not assumed away.** After a shot settles, each player's client sends the hash
of the table as part of its next message; a different hash stops the game with "Your games
differ" and keeps both logs. If that ever happens, it is a bug in the module or an engine, and the
logs show which.

**Where it stops.** A modified client can show the path a shot will take, or work out the best
shot. No protocol can prevent that, since every client must be able to simulate a shot. A friend
can cheat a friend at pool; that is fine, and nothing more is built against it. A player who does
not shoot is handled by the game (a clock per turn), not the server.

### 6.3 Werewolf

The hard part is hidden information: each player knows only their role, the wolves know each other,
the seer learns one role per night, and night choices are secret. Three ways:

| | Narrator (**recommended**) | Host deals and plays | No dealer: mental poker |
|---|---|---|---|
| Who knows everything | the narrator, who does not play | the person whose client deals, who also plays | nobody |
| Protects against a player peeking | yes | no | yes |
| Protects against the dealer changing roles mid-game | yes, by commitment (below) | yes, by commitment | yes |
| Protects against the dealer telling others | no | no | yes |
| The seer's question and the wolves knowing each other | the narrator answers | the dealer's client answers | needs further protocols, and a player asked for their role can still lie unless the answer is provable |
| Size | small | small | several times the game: commutative encryption of the deck (Shamir, Rivest, Adleman, "Mental Poker", 1979) and zero-knowledge proofs of correct shuffling |

The party game has a narrator who does not play; friends know how to pick one. That is what a
group actually needs: everyone else's roles stay secret from everyone but the narrator, and the
narrator is a person they chose.

**How it runs.**

1. At the table, each client makes a key pair for this game only (X25519) and sends the public
   half in a signed message. The identity key is not used for encryption.
2. The narrator's client draws the roles with commit-and-reveal randomness among all seats (so the
   narrator cannot pick who is a wolf either), then sends, for each seat, the hash of (role, a
   random salt), and to each seat its role and salt encrypted for that seat's key. Messages are
   sent to the whole table as ciphertext; the server never reads a role, and needs no private
   message (§4.4).
3. At night, wolves, the seer and others send their choices encrypted for the narrator; the
   narrator's client answers, encrypted for whoever asked. The wolves are told each other by the
   narrator.
4. By day, votes are ordinary signed messages: in werewolf they are public anyway.
5. At the end, the narrator's client publishes every role, salt and answer. Every client checks
   the commitments and compares what it was told with what the narrator says it told it, and says
   so at the table if anything differs.

That protects against a narrator who changes a role or an answer and hopes nobody notices, and
against the server reading or changing anything. It does not protect against a narrator who
leaks to a friend; nothing short of the third column does.

**"Host deals and plays"** is the same with the narrator's client inside a player's: useful for
five friends without a sixth. The panel says so plainly ("Mo's client deals. Mo could look.") and
nothing more is promised.

The host provides the encryption (seal for a seat's key, open with one's own), so that each game
does not write its own; it is implemented once and tested once. That is part of the werewolf
step, not the first one.

### 6.4 Where the design stops, and why

The system guarantees what follows from signatures, ordering and lockstep: no forged move, no
outcome a player can simply claim, no secret the server can read, and a record anyone at the table
can check. It does not try to stop a person who runs a modified client from seeing more than the
game shows them, or a trusted narrator from betraying that trust. For games among people who
share a server, being able to show afterwards that someone cheated is enough; preventing it would
cost far more than the games are worth.

## 7. How it looks to a person

### 7.1 Inviting

From a text channel, a conversation, or the voice channel one is in: **Play → Pool**. The client
makes a table bound to that channel or conversation (for a voice channel: bound to the voice
channel, so whoever can see it can join) and posts an invitation as an ordinary signed message:

- in a text channel or conversation: there;
- from a voice channel: in a text channel the person picks (voice channels have no text,
  `server/src/ws.rs:630-640`), the last one used offered first.

The message's text is for people whose client has no games, the `meta` for those whose does:

> Mo started a game of pool (2 players). Join it from Schatter for desktop, 0.2 or later.

```
meta: {"game":{"v":1,"name":"Pool","wasm":"<sha-256>","table":"<id>","channel":"<id>","seats":2}}
```

A client with games shows a card in its place: the game's name, who is at the table, **Join**,
**Watch**. A conversation invitation makes a private table for two with no further rule, because
only the two can view the conversation.

### 7.2 Joining and watching

Join puts the client at the table and opens the panel beside the channel and the voice controls.
Seats are taken in the game's own messages (first come, in the relay's order), so "join" and
"play" are the game's business: the server only knows who is at the table. Whoever is at the table
without a seat watches; watchers get every move, replay the log and see the game as players do,
except what is encrypted for someone else.

### 7.3 Beside voice

The panel is part of the window, like the stage of watched screens, and voice goes on as it is. A
game makes no sound of its own: it may name one of a few sounds the native host makes (a ball on a
ball, a cushion, a pocket, a cue) and how loud, and they are heard on this machine only, never in
the call (`native/crates/game/src/sound.rs`).

### 7.4 Leaving, dropping out, coming late, coming back

- **Leaving**: closing the panel leaves the table. The others see a seat empty; the game decides
  what that means (pool: the other wins after two minutes unless the player comes back; werewolf:
  the narrator decides).
- **A lost connection**: the native client already comes back by itself (`docs/ARCHITECTURE.md:393-403`);
  it joins its tables again. The game kept running in the window meanwhile. It asks the table for
  the messages it missed (numbered per sender, so it knows which); any client at the table answers
  from its log, and the signatures make it not matter who answers.
- **Late joiners** are the same: they get the log, check it, replay it.
- **A server restart** forgets tables. The first client back makes the table again with the same
  `id` and channel; the others join it; logs fill the gaps.
- **The narrator drops out**: the werewolf game waits for them. The narrator's secrets exist only
  in the narrator's client, by design.

### 7.5 The end

The game says it is over and offers a line ("Mo beat Alex at pool, 8 balls to 5"). The host
offers each player to post it; nothing is posted without that. The author of the invitation can
also edit it to say the game is over, with the edit that exists (`schatter-edit-v1`).

### 7.6 Clients without games

They see the invitation's text and the result if someone posts it, nothing else: table frames go
only to clients at a table, and both the core and the web client skip frame types they do not
know (`core/src/wire.rs:873-876`, `client/src/lib/server.svelte.ts:860`). A server without the
`table` feature: neither client offers games there, and both say why on an invitation card.

## 8. A first step that is small

**What it proves**: a module runs in the box in the native client, draws, gets input, talks through
the relay, stays in lockstep with another client, keeps a signed log, and survives someone leaving
and coming back. One game: **pool for two** (simplified eight-ball), with watchers.

**What it does not have yet**: the web client, werewolf, games from files, encryption between
players, pictures in games, text input, sound, a clock per turn beyond a simple one.

### 8.1 Changes by part of the repository

| Part | Change | Rough size (my estimate) |
|---|---|---|
| `server/` | Tables (§4.4): frames in `proto.rs`, handlers in `ws.rs`, state in `app.rs`, a bucket in `budget.rs`, `--no-tables`, the `table` feature tag. Tests in `tests/protocol.rs`. | ~300 lines, ~300 lines of tests |
| `proto/` | `game_payload`, the signed string of R.3. | ~15 lines |
| `core/` | `Request::TableJoin/TableLeave/TableSend`, `Frame::Table/TableData`, each bounded (data ≤ 4096 bytes decoded, `users` ≤ 16, unknown tables dropped); signing and checking game messages. Tests in `tests/hostile.rs` (a server that sends data for a table one is not at, oversize data, a forged `from`, a reordered or replayed message, 10 000 frames at once) and lines in `tests/damaged.rs`; `tests/session.rs` against the real server. | ~200 lines, ~250 lines of tests |
| `native/crates/game` (new) | The host: wasmi with fuel and limits, the imports of §5.3, the shape list, the log, commit and reveal; no GPUI in it, so a test can run a module headless. | ~900 lines, ~400 lines of tests |
| `native/src` | A thread for the running game; the panel in `ui.rs` drawing the shape list on a `canvas`; table frames in `net.rs`; invitation cards; the consent dialog is not needed yet. `e2e.sh`: two clients play a scripted game to the end and compare hashes. | ~500 lines |
| `games/pool` (new, outside every workspace, built for `wasm32-unknown-unknown`) | Table, physics in integers, rules, aiming with pointer and keys, drawing. The built `.wasm` is included in `native/`. | ~1200 lines of Rust; size of the `.wasm` not known |
| `docs/` | ARCHITECTURE: the relay under the protocol and in "Clients are not trusted", the game host and its thread under "The native client", whatever gap is left open under "Known gaps". | — |
| `client/`, `desktop/` | Nothing now. | — |

New dependencies: in `native/`, wasmi (with `wasmi_core`, `wasmi_ir`, `wasmi_collections`,
`wasmparser`; `spin` is there; `libm` 0.2.15 → 0.2.16); nothing in the server or the core.

### 8.2 The order after it

1. **Pool in the native client** (above).
2. **The web client** runs games: a worker file in the client build, the same imports in
   TypeScript, the shape list on a 2D canvas, table frames in `protocol.ts`. Roughly 600 to 800
   lines. This comes before werewolf because a party game is only played if everyone's client has
   it, and many people will be on the web client. The Electron shell gets it for free.
3. **Werewolf**: per-game keys and sealing in both hosts, more seats, the narrator. The X25519 and
   AEAD code in the native host would come from RustCrypto crates (pure Rust; their effect on the
   lockfile not checked); in browsers from Web Crypto where it has X25519 (support not checked
   here) or a small module.
4. **Games from files**, with the question of §5.6, pinned by hash.
5. **Pictures** a game registers once, and a little sound through the native mixer.
6. Only if a fast game is wanted: **data channels on the voice server** (§4.6).

A mobile client, whichever way it is built, either embeds wasmi through the Rust core or runs
modules in its web view; the interface is the same.

## 9. Decisions for the owner

**Decided by the owner (2026-11-24):**

1. **The relay: yes**, and the server must be able to switch it off without a restart. Built so:
   a setting in the database, changed only by a signed action of the owner or an admin
   (`{"k":"tables","on":…}`, its own kind rather than a field of `server_update`, which is the
   owner's alone and which an older server would have answered with "nothing to change"),
   checked at every request and written to the audit log in the same transaction; `--no-tables`
   (`SCHATTER_NO_TABLES`) keeps tables off against it; switching off ends every table at once.
   **Off on a new server**, and on a server that is updated: the owner leans towards safety,
   and the relay, however small, is a new way for members to make the server send to each
   other, on a budget but still a cost and a surface (Known gap 19 in the architecture
   document). That a server has games should be its admins' decision, one action away, not a
   side effect of an update; and a server that never plays loses nothing. The cost is one
   action before the first game, which the client says plainly ("Games with others are
   switched off on this server.").
2. **Only games that ship with the client.** Nothing changes for that: no module is ever
   taken from a message.
3. **Werewolf: still open.** The narrator (below) is recommended.

The questions as they were put, each with what I recommend:

1. **May the server have a generic relay for tables (~300 lines, feature `table`, off with
   `--no-tables`)?** Recommended: yes. The alternative that adds nothing (messages) stores every
   move for good and shows it as text; peer to peer shows addresses and needs STUN.
2. **At first, only games that ship with the client, or any module someone posts?**
   Recommended: only shipped games until the web client runs them too; then modules from files,
   with the question of §5.6.
3. **Werewolf: a narrator people trust, or a deal secret from everyone?** Recommended: narrator,
   with commitments so changes show; "host deals and plays" offered and labelled.
4. **Where do game sources live, and how does the `.wasm` get into the client?** Recommended:
   `games/<name>/`, built with a pinned toolchain; the built `.wasm` is committed with its hash and
   CI rebuilds it and compares. Whether Rust's output for `wasm32-unknown-unknown` is reproducible
   across machines was not checked; if it is not, CI builds it and the native build takes it from
   there.
5. **Should tables be listed beside a channel without an invitation (like who is in voice)?**
   Recommended: no. It would need the server to announce tables to a channel's audience, which is
   more server and more traffic; an invitation is a message, and messages already have rules.
6. **Should results be posted by themselves?** Recommended: never; offered to each player.
7. **May relayed frames skip the server's one turn?** Recommended: not until measured. They change
   nothing in the database, but the check of who may see the channel would race changes of the
   list.
8. **Is "games" the name, or is this "add-ons" in general** (a poll, a whiteboard, a timer)?
   Recommended: build it general, call it games in the interface. Nothing in the relay or the
   host is about games; an add-on that is not a game would have to answer the same questions.
9. **The numbers** (16 at a table, 4 tables per member, 10 frames and 8 kB a second, 4 kB a
   frame, 2 MB modules, 16 MB memory): recommended as a start, to be changed by measurement, and
   set in the server only (`limits` says them to clients, as for files).

## 10. Risks

| Risk | What limits it |
|---|---|
| A bug in wasmi lets a module out of the box | wasmi is audited (earlier versions), fuzzed upstream, and pure Rust; modules from others come only in step 4 and need a yes. A game runs on its own thread; it still runs in the client's process. |
| A game that looks like part of Schatter asks for something (a key file, a code) | No text input; the panel is framed and named as the game's; the host never shows a game's text outside the panel. |
| A game that burns CPU or memory | Fuel and memory limits; it ends itself. |
| A table used to flood a member | Budgets per member; at most 16 at a table; nothing sent to a connection with more than 1 MB unread. |
| Two clients compute different games | State hashes after every shot; logs kept; the module and the engine are the only suspects. |
| The server reorders or withholds table frames | Numbering and signatures show it; the game stops rather than diverge silently. It can always withhold, as it can messages. |
| wasmi is too slow for some game | Pool is far within; a game that needs more is a reason to look again, not to start with a JIT. |
| Relayed traffic makes everyone wait longer for the server's turn | 10 frames a second per member at most; measured in the first step against Known gap 12's numbers. |
| The relay grows a game feature at a time | The rule: nothing about a game in a frame, ever. A game that needs the server is a game that is not built. |
| GPUI changes `canvas` or painting in a later version | The shape list is small; the draw code is one function. |

## 11. Prior art, where it decided something

- **ICQ and MSN Messenger** started a game from a conversation, and the other side accepted with
  a click. That is the invitation of §7.1. (From memory; how their games were delivered was not
  checked.)
- **Discord Activities** run a web page in a frame, served through Discord and made by the game's
  developer, who runs their own servers; **Telegram's games** are a link to a page the developer
  hosts, started by a bot. Both need servers of third parties and run whole web pages; both are
  what "nothing phones home" rules out. (From their public documentation, not re-read for this.)
- **Steam Remote Play Together** runs the game on one machine and streams it to the others, whose
  input goes back. Schatter could do that with screen sharing, but would need to inject input
  into someone's desktop, which is not something to offer.
- **Mumble and TeamSpeak** take plug-ins as native libraries with the client's rights (§5.1).
- **WASM-4** shows that a tiny, fixed WebAssembly interface is enough for real games, runs the
  same cartridge in browsers and natively, and does netplay by relying on determinism (§5.3,
  §6.2). Its netplay is peer to peer over WebRTC, which is the part not taken.
- **Lockstep in strategy games** (Age of Empires sent players' commands, not units, and compared
  checksums to find desyncs; Bettner and Terrano, "1500 Archers on a 28.8", 2001) is the model of
  §6.2: send what the players decided, let every machine compute the rest, and check that they
  agree.

## 12. Not known yet

- How large wasmi makes the native binary, and how fast it runs a pool step on a slow machine.
  Both to be measured first in step 1.
- How much fuel corresponds to a few milliseconds, per machine.
- Whether a browser accepts a check of a module's features cheaply enough (no relaxed SIMD, no
  threads) before compiling it.
- Whether Rust builds of a `.wasm` are reproducible across machines (question 4).
- Whether browsers in use have X25519 in Web Crypto (step 3).
- What the relay costs the server's turn under load (question 7).

## 13. Not built (in this design, at all)

- Private messages in the relay; tables listed by the server; tables kept across restarts.
- Signatures of game publishers and a list of trusted publishers.
- Games across servers, over a mesh, or by messages for very slow links (possible later for turn
  games, since moves are small and signed).
- Mental-poker werewolf.
- Fast real-time games.
- Saving a game to disk.

---

## Reference

### R.1 Relay frames

```
client → table_join  {id, channel}
client → table_leave {id}
client → table_send  {id, data}            data: base64, ≤ 4096 bytes decoded
server → table       {id, channel, users}  users: identity keys, ≤ 16
server → table_data  {id, from, data}      from: set by the server
```

Refusals use the existing `error` frame: `not_found` for a table that does not exist, is bound to
another channel or to one the member may not view; `rate_limited`; `bad_request` for a malformed
field (these three exist, `server/src/ws.rs:37-61` and the budget refusals); and a new code,
`full`, for a seventeenth member or a fifth table.

### R.2 Limits

| | Value |
|---|---|
| People at a table | 16 |
| Tables per member | 4 |
| Tables per server | 1024 |
| `data` | 4096 bytes decoded |
| Budget `tables` | 20 frames at once, 10 a second; 32 kB at once, 8 kB a second (decoded) |
| Not sent to a connection with more unread than | 1 MB |
| Game module | 2 MB |
| Game memory | 16 MB |
| Shapes per frame | 10 000 |
| Messages from a game | 10 a second |

### R.3 The signed string of a game message

```
schatter-game-v1\n{server_id}\n{table_id}\n{module_sha256}\n{n}\n{sha256(data)}
```

`n` counts the sender's messages at this table from 1. The signature and `n` travel inside `data`
together with the game's bytes; the receiving core checks the signature against `from` before the
game sees anything, and a gap or a repeat in `n` is reported to the game as such.

### R.4 The game's interface, as a list

Called by the host: `start(seats, own seat or watching, table, module hash)`, `message(seat,
bytes)`, `input(kind, x, y, key)`, `frame(now_ms)` → whether to call again, `seats(changed list)`.

Given to the game: `shape(…)` for each kind of §5.3, `send(bytes)` → accepted or not,
`random(buffer)`, `commit(secret)` and `reveal()` (helpers over `send`), `log(text)`,
`finish(text)`; from step 3, `seal(seat, bytes)` and `open(bytes)`.

Names and the exact encoding (how a list of shapes is laid out in the game's memory) are left to
the first step; the list above is the whole of what it may contain.
