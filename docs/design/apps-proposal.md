# Design: small apps in the native client (proposal)

Status: **built** (2026-12-08), steps 1 to 4 of §7, as `docs/ARCHITECTURE.md` → "The native
client" → Apps now says. Differences from what is below: the folder is also read once when the
program starts; an app whose file has the hash of a built-in game is that game; an app for
several played at one window keeps no blob; and the notepad (`games/notepad`) found what the
interface still lacks: measuring text (shape 6 is drawn in a proportional face), a way for an
idle app to sleep rather than ask for frames, Home and End. Written 2026-12-08 against commit `53fb4a3`. Every statement
about this repository names the file and line it was checked against at that commit; what was
not checked says so. The owner's answers of that day are in §8; the questions still open are
in §9.

## 0. In short

A person should be able to add a small app to their native client: a timer, a notepad, a dice
cup, a whiteboard for the people in a channel, a game someone wrote. The client already runs
two games as WebAssembly modules in a closed box (`docs/ARCHITECTURE.md:1312-1372`); they are
compiled into the program (`native/src/play.rs:276-293`). This proposal lets the same box run
modules from a folder.

**Recommendation**

1. **An app is a game module.** The interface of `native/crates/game/src/lib.rs:14-39` stays as
   it is, version 1, and gets three additions of the kind it has had before (`sound`, input
   kinds 5 and 7: `lib.rs:36-39`): a blob the app may keep on this machine, typed text as
   input, and a few words about itself inside the module. Nothing is taken away, so **pool and
   Schrottdrift are apps as they are, byte for byte**: the same file, the same hash, still
   played against the web client (§3).
2. **Apps come from one folder**, `apps/` beside `settings.json`. A file the person put there
   is listed in the Games menu under a heading of its own. Nothing is ever taken from a message
   or a server: decision 2 of the games proposal (`docs/design/games-proposal.md:767-768`)
   stands.
3. **Nothing changes in `server/`, `core/`, `proto/` or `client/`.** An app for several people
   uses the tables there are (`docs/ARCHITECTURE.md:460-502`), is invited to as a game is, and
   its messages are signed with the string there is (`proto::game_payload`). The web client
   shows such an invitation as its text, as it does today for a game it does not have.
4. **An app gets no more of the client than a game does.** It cannot read messages, members,
   files, the network, the clipboard or the key, because no import gives them. What it gains is
   64 kB of its own on disk.

## 1. Intent

The owner, 2026-12-07 and 08: "We need plugins." "Only for native client. like small apps or
something." "Also the current games should be able to be ported." And of what an app may do
beyond a game: keep data of its own, and talk to other people's copies (§8).

The games proposal asked whether "this is add-ons in general (a poll, a whiteboard, a timer)"
and recommended to "build it general, call it games in the interface"
(`games-proposal.md:793-795`). The host was built that way: nothing in it is about games. What
is missing for an app that is not a game is small, and listed in §2.

## 2. What is there, and what an app lacks

| | today | for apps |
|---|---|---|
| The box: wasmi, fuel, 16 MB, no floats, six imports and nothing else | `runtime.rs:227-249`, `runtime.rs:671-690`, ends at `runtime.rs:20-62` | unchanged |
| Drawing: six kinds of shape, text among them | `shapes.rs:8-15` | unchanged |
| Input: pointer, wheel, arrows, Enter, Escape, Space, `a`–`z`, `0`–`9` | `play.rs:404-420`, `runtime.rs:101-119` | **typed text** (§4.2) |
| Several people: a table, sealed messages, an invitation in `meta.game` | `seal.rs`, `play.rs:311-394` | unchanged |
| One person alone | not there: one window plays 2 to 16 seats (`table.rs:262-268`) | **one seat** (§4.4) |
| Which modules there are | a static list of two (`play.rs:276-293`) | **the folder** (§5) |
| What a module is called and how many it takes | in that list (`play.rs:266-274`) | **in the module** (§4.3) |
| Anything kept between runs | nothing | **a blob** (§4.1) |

## 3. Porting the games there are

Nothing has to be done to them, and that is the point of recommendation 1.

- `pool.wasm` and `schrottdrift.wasm` as committed in `native/crates/game/modules` satisfy the
  app interface, since it is the game interface plus things a module may leave out. Copied
  into `apps/`, each runs as an app. Because the bytes are the same, so is the SHA-256 an
  invitation names (`play.rs:312-313`), and a table of one person with the built-in pool, one
  with pool from their folder and one in a browser is one game.
- Both stay compiled in as well. A client must play pool with a browser without the person
  having installed anything, and `e2e`, `interop.mjs` and `client/scripts/game.check.mjs` hold
  the two clients to the same bytes (`docs/ARCHITECTURE.md:555-558`).
- Their line in `GAMES` keeps what the module does not say about itself (name, players). A
  later version of a game may carry the words of §4.3 instead; that changes its hash, so both
  clients take the new file together, as with any new version (`games/pool/build.sh`).
- A module with the same hash as a built-in one is listed once, as the built-in one.

So "ported" means: after step 1 (§7) the two games are the first two apps, and step 1's tests
play pool from a folder against pool compiled in.

## 4. The additions to the interface

All three are optional and inside version 1, as `sound` was: a module that asks for an import
the host lacks is refused by that host (`runtime.rs:671-690`), and a module leaves aside an
input kind it does not know (`lib.rs:38-39`). The web client's host gets none of them in this
proposal, so a module that imports `load` or `save` does not run there. Pool and Schrottdrift
import neither.

### 4.1 A blob of its own

| import (module `schatter`) | |
|---|---|
| `load(ptr, cap) -> i32` | writes what was saved, at most `cap` bytes; answers its length, 0 for nothing saved, −1 when it is longer than `cap` |
| `save(ptr, len) -> i32` | keeps `len` bytes (0 forgets); 1 kept, 0 refused (rate, or the disk) |

- **One blob, not keys and values.** An app that wants a structure writes one. The host has
  nothing to list, count or name.
- **64 kB an app.** More is a fault and stops the app, like a message too long.
- **Whose it is: the file's.** `apps/notes.wasm` keeps `apps/notes.data`. The person sees which
  file owns what, a new version of the file keeps its data, and no two apps can claim one
  name. A built-in game has no blob (it has no file); from the folder it would.
- **Written as every file here is**, through a temporary file and a rename
  (`docs/ARCHITECTURE.md:1390-1392`), on the game thread: a slow disk holds up the app that
  saves and nothing else. At most 2 saves at once and one every 5 seconds after; paid for in
  fuel like the other imports (1 000 a call, 4 a byte: `runtime.rs:38-40`).
- **Read as hostile.** A `.data` file is anyone's bytes: read to 64 kB and no further, handed
  over unparsed. The host makes no sense of it.
- **Never shared state.** What is saved differs between the people at a table, as `random`
  does (`lib.rs:33`). An app that puts it into what all compute falls out of step, and its
  table ends; it is for a person's own things. What several share has to travel as messages.

### 4.2 Typed text

A new input kind, 8: `key` is one character as the person's keyboard made it (a Unicode scalar
value, never a control character). Backspace (8), Tab (9) and Delete (127) join the keys of
kind 4. An app that takes text draws it itself, with shape 6.

Not checked: what Rune hands over while a character is being composed (dead keys, an input
method). If it hands over only finished text, kind 8 is that text one character at a time; if
not, step 2 says what is missing.

There is no clipboard, in or out. Paste would hand an app whatever the person last copied
from anywhere.

### 4.3 What a module says about itself

A custom section named `schatter-app`, at most 1 kB of JSON, every field held to a form as an
invitation's are (`play.rs:357-374`):

```
{"v": 1, "name": "Whiteboard", "seats": [1, 8], "about": "Draw together."}
```

- It is inside the file, so the hash covers it, and it is read without running anything: the
  host walks the module's sections itself (an id and a length each), reads no more than the
  2 MB a module may be, and takes the first section of that name. wasmi is told to ignore
  custom sections (`runtime.rs:246`) and still is.
- `name`: 1 to 32 characters, none a control character (as `play.rs:360-362`). `seats`: two
  numbers, 1 ≤ min ≤ max ≤ 16. `about`: at most 128 characters, shown as plain text.
- Without the section, or with one that does not read: the name is the file's, cut to 32
  characters, and the app is for one person. It is never refused for that.
- The name is what the module claims, and is shown as a claim: under "Your apps", beside the
  file's name, never among the games that came with the program.

### 4.4 One person alone

An app whose `seats` allow 1 opens without a server and without a table: one seat, an
identity made for that run, the loopback (`table.rs:288-294`), as two seats at one window
play today. `hot_seat` holds seats to 2 at least (`table.rs:268`); it would hold them to 1.
Whether both games' modules refuse one seat by themselves was not checked; their line in
`GAMES` says 2 at least and keeps them from being asked.

## 5. The folder

`apps/` in the client's directory (`native/src/store.rs:344-368`), made with it, private to its
owner as the directory is (`store.rs:372`).

- **Read when the menu is opened**, on tokio's blocking pool, one reading at a time. No thread
  watches it.
- **Its ends:** the first 256 entries of the directory are looked at; of those, regular files
  ending in `.wasm`, at most 2 MB each by their size before a byte is read
  (`ends::MODULE`, `runtime.rs:22`), at most 32 of them, by name. What is left out is counted
  and said in one line ("5 more files were not read"). Links are not followed.
- **For each file:** its SHA-256 and the section of §4.3, nothing else. A file is compiled only
  when the person opens it, on the game thread, where a game is compiled today
  (`table.rs:377`). Not checked: how long wasmi takes to translate a hostile module of 2 MB;
  `native/crates/game/tests/hostile.rs` is where that gets measured before step 1 is called
  done.
- **A file that changes** between listing and opening is opened as it is then and named by
  the hash it has then.
- **Installing is copying a file.** The menu has "Open apps folder". There is no button in a
  message, no download by the client, no list on a server. A person may save a `.wasm` someone
  posted and move it there; that is two deliberate acts outside the app box, and the client
  takes no part in it.

**With others.** An invitation to an app is the invitation there is (`play.rs:311-321`): name,
hash, table, channel, seats. `Invitation::playable` (`play.rs:388-394`) looks in the folder's
list after the built-in one, by hash, and holds the name and the seats to what that file
says. Someone without the file sees what they see today for a game they lack
(`native/src/ui/game.rs:53`), with the name the invitation claims and the first 8 digits of
the hash, so that two people can tell whether they hold the same file. Tables off on a server
means what it means for games.

## 6. What a hostile app can do

The person put it there, so it is theirs to blame, and it is still held as any module is
(`docs/ARCHITECTURE.md:1346-1352`). An app someone was talked into installing can:

- **Draw anything in its panel**, a false dialog included. The panel is drawn inside a frame
  the app cannot draw on, which names the file. It sees keys only while the panel has the
  focus, as a game does.
- **Send up to 10 messages of 4 kB a second to its table** (`runtime.rs:47-50`), signed by the
  host with the person's identity under `schatter-game-v1`, which names the server, the table
  and the module's hash (`seal.rs:24-43`). So it can say only "this module, at this table,
  sent these bytes": nothing that reads as a message, an action or another app's move. What
  it can send is what it was given: its input, its blob, its randomness.
- **Use the member's budget for tables** on that server while it runs. One app runs at a time
  (`docs/ARCHITECTURE.md:1445`), and closing it ends that.
- **Use a core** up to its fuel, 16 MB of memory and 64 kB of disk.
- **Fill its blob with nonsense**, its own.

It cannot read or write anything else, start anything, or outlive its panel: there is no
import for it. An invitation from someone else starts nothing; a person joins by a click, and
only a file they already have.

Two apps in the folder cannot reach each other: no shared blob, and a message at a table is
bound to one module's hash.

## 7. Steps

Each ends with the checks of `CLAUDE.md` for `native/`.

1. **The folder, and the games from it.** §5 without §4: list, hash, open, invite, join, one
   seat. `GameInfo` stops being `'static` (`play.rs:266-274`). Tests: pool from a folder
   against pool compiled in over a real server (`native/tests/e2e.rs`); a folder of 300 files,
   a file of 3 GB by its size, a link out of the folder, a file swapped between listing and
   opening, a module that is not one; an invitation that names a folder app's hash with
   another name or other seats.
2. **Words in the module, and text.** §4.3 and §4.2. Tests in
   `native/crates/game/tests/hostile.rs`: a section that runs past the file, 10 000 sections,
   a length of 2^32, JSON a megabyte deep, a name of control characters; input kind 8 into
   pool, which must leave it aside.
3. **The blob.** §4.1. Tests: a `.data` of 3 GB, one that is a directory, one that changes
   while read; a module that saves in a loop, saves 65 kB, loads into memory it does not
   have; the disk refusing a write.
4. **A first app that is not a game**, under `games/` or a new `apps/` in the repository, to
   find what the interface still lacks. A notepad would need all three additions.

`docs/ARCHITECTURE.md` → "The native client" takes the folder's ends, the blob and the new
input with the step that builds each; "Threads" and "Queues" there do not change in any step.

## 8. Decided by the owner (2026-12-08)

1. Apps are for the native client only.
2. They come from a folder on disk, not through chat.
3. Beyond what a game can do, an app may keep data of its own and talk to other people's
   copies. It may not read the channel and may not post.
4. The games there are must be able to become apps.
5. A proposal first, then code.

## 9. Still open, each with what I recommend

1. **What is it called in the window?** Recommended: the button stays "Games" (its words are
   the web client's), and the folder's files stand under "Your apps" in `native/locales`.
   "Plugins" promises more than a box with a panel.
2. **Is 64 kB of blob enough?** Recommended as a start; a whiteboard that keeps a picture
   wants more, and the number is one constant.
3. **More than one app at a time** (a timer beside a game)? Recommended: not now. Each is a
   thread and a panel, and "one at a time" is an end the architecture names.
4. **The date and time of day** for an app (a calendar, an alarm)? Recommended: not until an
   app needs it. `game_frame` counts milliseconds from the app's start (`table.rs:400`,
   `table.rs:489`); a timer needs no more.
5. **Should the web client run folder-less apps one day** (from the server's own files, say)?
   Not part of this; it would be the operator's code in the page, which the page already is.

## 10. Not in this design

- An app that stays when its people leave (a whiteboard still there tomorrow). A table lives
  in memory and ends with its last seat (`docs/ARCHITECTURE.md:465`, `:485`), and someone who
  comes late cannot catch up (`docs/ARCHITECTURE.md:1370-1372`). It needs the log the games
  proposal left for later, not something of apps' own.
- Reading the channel, posting, mentions, notifications, files, links, the clipboard, the
  microphone, sound of an app's own, pictures of an app's own.
- Installing from a message, a list of apps, updates, signatures of makers.
- Anything in the server.
