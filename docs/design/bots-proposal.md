# Design: bots (proposal)

Status: **step 1 of §9 is built** (the mark, who added a bot, what it reads, invites for bots
and the list of bots, in the server, the core and both clients; how it works now is in
`docs/ARCHITECTURE.md` → "Bots"). **Steps 2 and 3, panels and presses, are built in the server, the
core, both clients and `bots/example`** (the wires of §12 and §13; `docs/ARCHITECTURE.md` →
"Panels", "Presses"). **Step 4, the assistant, is built** (`bots/assistant`; `docs/ARCHITECTURE.md` → "The
assistant"); the card has no note of whoever added it, so the bot states where its answers are
made itself. **Step 6 is built in the server, the core and both clients** (progress and
kept panels, the wire of §14). **Steps 7 and 8 are
built** (`bots/music` and `bots/film` on `bots/media`, with `send_screen_audio_at` and
`http::get_range` in the core and deafened connections given no new voice lines in the server;
`docs/ARCHITECTURE.md` → "In voice"). **Step 5, commands, is built in the server, the core, `bots/example`
and the web client** (the wire of §15; `docs/ARCHITECTURE.md` → "Commands"); the native client
has no palette yet. The rest is a proposal, with a mock of it on the specimen page
(`client/src/specimen/Bots.svelte`, made-up data, no protocol). Written 2026-12-07 against commit `53fb4a3`. Every frame,
name and number below is a sketch to be argued with, not a description of the code. What exists
today: `core/` is written so that a bot can stand on it (`docs/ARCHITECTURE.md` → "The Rust
core"), a message's `meta` can carry structured data its author signs (the game invitation is
the precedent, `client/src/components/GameInvite.svelte`), and nothing else. The protocol has no
mark for a bot, no commands and no buttons.

## 0. In short

A bot is a member that is a program. People should be able to tell at a glance that it is one,
see what it can read, give it an order without guessing at syntax, and know whether the order
arrived. The bot gets a small, fixed set of things it can show, drawn by the client in the
client's own design, and no way to bring code, colour or layout of its own.

## 1. What is wrong elsewhere

Telegram's bots are the most used, so they are the measure. Where they fall short:

| | Telegram | Here |
|---|---|---|
| T1 | A bot looks like a person, with a small label. | A bot has a shape of its own (§3.1). |
| T2 | Whether a bot reads a group ("privacy mode") is invisible to the group. | Its card lists what it can see, from the channel lists (§3.2). |
| T3 | A button press leaves no trace: a spinner, then perhaps something. A bot that is down looks like a slow one. | A press is signed, answered, and says so when nobody took it (§5). |
| T4 | Commands are text. Two bots with `/start` collide; arguments are guessed. | A command is addressed to one bot's key and has named fields (§6). |
| T5 | A bot can replace the keyboard under the composer. | The composer is the person's. Nothing a bot sends changes it. |
| T6 | Mini apps load code from wherever the bot says. | No code is loaded (principle 5, and the desktop shell's rule). See §8. |
| T7 | A press is the platform's word that someone pressed. | The bot checks the presser's signature itself; a server cannot press for anyone. |

## 2. What a bot is

A key, like everyone (principle 1). No token, no registry, no account to make it.

- **The mark is the server's, set by a person.** An admin states in a signed action
  (`{"k":"bot","user":…,"on":true}`) that this member is a bot; members then carry `bot: true`.
  A member cannot mark itself and a bot cannot unmark itself. The feature `bot` says a server
  has this.
- **A bot holds no role**, `regular` included: that role earns cases by being connected, which a
  program is all day. Giving a bot a role is refused, and so is marking someone who holds one.
  As built.
- **What it may see and do is the channel lists that exist** (`view`, `send`, `react`, …). No
  second permission system.
- **Only a marked bot may send a panel** (§4), and a press (§5) goes only to a marked bot. Both
  are decided from the database at each request.

**Left open, and said so:** nothing stops a person from running a program under an unmarked
key. The mark says "an admin vouched that this is a program", not "everyone unmarked is a
person". It goes under Known gaps when built.

## 3. How a bot looks

Held to `docs/design/identity.md`. No new token is needed.

### 3.1 The shape

People are discs and carry the colour (L3). **A bot is a square**: a tile with `--radius-s`,
filled with `--fill`, its glyph or initial in `--text-2`. A bot's uploaded picture is shown
inside the square, in grey (open, §10): the square has to survive a picture that imitates a
person's.

- Its name in a message is set in `--text-2`, the tone of secondary writing, followed by the
  word "bot" in `--text-3`. No badge, no pill, no accent: the accent is for what is yours or
  new (L2).
- In the member list, bots are a section of their own, "Bots", folded like guests, below them.
- Mentions, replies and notifications show the square wherever they would show a disc.

Someone who sees a screenshot can tell bot from person without reading a word, in every theme,
because shape is not a theme's to change.

### 3.2 The card

A bot's card (the person card, `PersonCard.svelte`) says, in a well, one line each:

- Added by *name*, *date*. (The marking action, from the audit log.)
- Reads: *n* channels. Writes: *m*. Opening the line lists them.
- Connected, or not connected since *time*.
- Its commands (§6), as a list one can start from.

A person's cosmetics (skins, cases, backgrounds) are not offered to a bot.

### 3.3 Words

"Bot", lower case inside a sentence. Empty states as elsewhere: "No bots here." "This bot has no
commands." Failure says what happened: "No answer from *name*." "*name* is not connected."

## 4. Panels

What a bot shows beyond text. A message of a bot may carry `meta.ui`, signed with the rest
(`msg2`):

```
ui: { v: 1, blocks: [ … ] }

{ k: "fields",  rows: [[label, value], …] }          a well, one line each
{ k: "status",  state: "idle"|"busy"|"done"|"failed", text }
{ k: "buttons", items: [{ id, label, tone? }] }      tone: "danger" or absent
{ k: "choice",  id, label, options: [{ id, label }] }
```

- **The client draws, the bot names.** Each block is one of the client's existing parts: the
  well of the person menu, `.btn`, the menu. A bot supplies no colour, size, picture or markup.
  Labels and values are plain text, never parsed for formatting or links.
- **Everything has an end.** Sketch: 6 blocks, 8 rows of fields, 2 rows of buttons with 5 each,
  12 options, a label 40 characters, a value 120; all inside the `meta` limit that exists. The
  server checks kind, count, length and that ids are ids and unique, and refuses the message
  otherwise, so no honest client is handed a panel it must repair.
- **`content` is the fallback.** A client that does not know panels shows the text, which the
  bot writes to stand alone.
- **A panel changes by a signed edit**, which exists. The message says it was edited, as any
  does.
- **Shown only when the author signed it and is marked a bot.** Otherwise the text alone.
- **Where it sits.** Fields and status are part of the message body. Buttons ride the bottom
  edge of the row, where reactions ride (L6, §9 of the identity document), at `--h-small`; a
  message with both keeps its reactions on the edge and takes the buttons into the row. One
  primary action per panel at most is not offered at all: a bot's button is never the accent
  at rest, since the accent says "yours".

## 5. Presses

```
presser                       server                              bot
  press {channel, msg,   ─▶   may see the channel now?      ─▶   press {…, from, sig}
         button, id,          message there, by a bot?
         ts, sig}             button in its stored meta?
                         ◀─   press_sent {id, to}
                                                             ◀─  edit / send (signed, as ever)
```

- Signed as `schatter-press-v1\n{server_id}\n{channel_id}\n{msg_id}\n{button_id}\n{press_id}\n{ts}`,
  in `proto/`. A `choice` is pressed with its option's id.
- The server stores nothing and passes the press to the bot's connections only. `to` is how
  many took it: 0 means the client says "*name* is not connected" at once and nothing is queued.
- The bot checks the signature (the core does, as for everything that passes through), so a
  server cannot press in anyone's name.
- Presses are on the presser's budget in `budget.rs`; a press for a message, button or bot that
  is not there is refused like one the presser may not see.
- **What the presser sees:** the pressed button takes the accent (it is theirs), the one waiting
  indicator runs, and it ends in the bot's edit or reply, or after a fixed time in "No answer
  from *name*." Others see nothing until the bot says something (open, §10).

## 6. Commands

- **A bot declares its commands**, signed, stored by the server, bounded (sketch: 20 commands;
  a name of lower-case letters and digits; a description of 100 characters; 4 arguments, each
  `text`, `number`, `member`, `channel` or one of a list). They are asked for when wanted
  (`bot_commands`), not sent in `ready`.
- **Typing `/` at the start of the composer opens a palette**: a floating surface (the one
  kind there is), commands grouped under their bot's square and name, filtered as one types,
  only bots that can read this channel. Choosing one turns the composer line into the command
  with its arguments as fields: a member field completes like a mention, a list is a menu.
  Escape gives the composer back as text. Nothing a bot sends opens or changes the composer.
- **A command is a message**: `meta.cmd = {bot, name, args}` with `content` the readable line,
  signed by whoever ran it. The channel shows it as one quiet line, "*name* ran deploy
  staging", so nothing a bot does in a shared room was caused out of sight, and older clients
  see the text. In a conversation with the bot it is simply one's own message.
- No collisions: a command names its bot by key.

## 7. Looking after bots

**Bots** (owner and admins; built as its own entry in the server's menu, since only the owner
opens the server's settings): the list with each bot's square, who added it, what it reads;
"Add a bot" marks a member who holds no role (picked from the members, which needs the key to
have joined first) or makes an invite for a bot (one use, an hour to a week) that marks whoever
is newly admitted by it; remove takes the mark away. In the native client an invite for a bot is
made in its invite dialog, and the list is not built (marking stays in a person's menu).
Limiting a bot to channels is the channel settings that exist.

For whoever writes one: an example bot on `core/` in this repository, that answers a command
with a panel and a press with an edit, and is what the end-to-end tests run against.

## 8. What is left out, on purpose

- **Code from a bot**, in any form: web views, scripts, styles. Something richer than a panel
  goes the way games went: a module that ships with the client.
- **A keyboard under the composer**, and anything else that changes the person's controls.
- **Inline mode** (calling a bot from any conversation it is not in).
- **Payments.**
- **Pictures in panels.** A bot attaches files like anyone.

## 9. Roadmap

Each step is usable alone and ends on `main`. From step 1 on, each brings its tests where a
client misbehaves (`server/tests/protocol.rs`), where a server does (`core/tests/hostile.rs`, a
line in `core/tests/damaged.rs`), and what a hostile server can make the page draw
(`e2e/render.mjs`); each is built in the web client and in the native one; and each lists what
it leaves open under Known gaps. Size is relative: S a few days of work, L several weeks.

| | Step | What people get | Protocol | Size |
|---|---|---|---|---|
| 0 | **The look.** Done: this proposal and the mock on the specimen page. Left: the decisions of §10 and §11. | Nothing yet | none | |
| 1 | **A bot is a bot. Built.** The mark, the square everywhere a disc would be, the section in the member list, the card and menu without roles, marking from a person's menu, the line in the audit log; the list of bots (web), an invite that marks whoever joins by it, and on the card who added the bot and what it reads. | Bots that exist today as plain members can be told apart. | features `bot`, `bot_invite`; two actions, `bot_reads` | M |
| 2 | **Panels. Built, but for the native client.** There is: feature `panel`, `meta.ui` checked by the server as §12 has it, `core::panel::Panel` read only from a signed message of a member marked a bot now, sent and edited by `Handle::say_panel` and `Handle::edit_panel`, and `bots/example`, which answers when named with a panel and edits it once. The web client draws them (`Panel.svelte`). Not there yet: drawing in the native client. Buttons do nothing yet. | Bots that report: builds, rotas, anything stated in lines. | `meta.ui`, checked | M |
| 3 | **Presses. Built in the server, the core, `bots/example` and the web client.** There is: feature `press` with the wire of §13, the signed string in `proto`, a budget of the member's, nothing kept; `Handle::press` and `State::press` in the core, which checks the presser's signature, the time and repeats before a bot is told; `bots/example`, whose buttons and choice edit its panel and name who pressed; pressing in the web client with its states (yours, waiting, "No answer from *name*.", "*name* is not connected."). Not there yet: pressing in the native client. What is left open is Known gap 35 in `docs/ARCHITECTURE.md`. | Bots one can answer with a button. | feature `press`, one signed string, a budget | M |
| 4 | **The assistant. Built.** `bots/assistant` answers when named in a channel and in a conversation with it, by a model its operator points it at (an OpenAI-compatible endpoint, which local model servers speak, or the Anthropic Messages API, both streamed, no tools); the answer is one reply that arrives by few signed edits, "Stop" is a press only the asker's counts for, and each answer says what was read ("Read: 38 messages of #plans", "Since: Monday 14:02 UTC"). It reads only the place it was asked in, back to a bounded window (decision 8); one answer per place, a bounded queue, a budget per person per hour of its own; a long answer is cut and says so. No protocol was added: the edits fit the budgets that exist (`messages`, the daily text), and the operator's note, which has no place on the card yet, the bot says itself in its first message of a conversation and in `help`. Left open: Known gap 42 in `docs/ARCHITECTURE.md`. | The first bot most servers will want. Needs steps 1 to 3 and no commands. | none | M |
| 5 | **Commands. Built in the server, the core, `bots/example` and the web client.** There is: feature `commands`, a list declared and signed by the bot and checked by the server as §15 has it, `bot_commands` asked for when the palette opens, a command as a message whose `cmd` the server checks against the list stored now, `core::command` (`Handle::set_commands`, `bot_commands`, `run`, `Run::of`, `State::command`), `bots/example` with `/deploy` and `/roll`, and in the web client the palette, the fields and the quiet line. Not there yet: the native client, and a bot's commands on its card (§3.2). What is left open is Known gaps 38 and 39 in `docs/ARCHITECTURE.md`. | Orders without guessing at syntax. | declared commands, `meta.cmd` | L |
| 6 | **Progress, and a panel that stays. Built in the server, the core and the web client.** There is: feature `progress`, a block counted on by each client's clock (§14.1); feature `kept`, a bot's panel message kept at the top of a channel by a person who may manage messages there, by a signed and logged action, one per bot, three a channel (§14.2); in the core `Block::Progress`, `State::kept`, `Handle::ask_kept` and `Handle::keep`; in the web client the bar with one clock for the page, the kept panels above the messages, folding, and keep and let go in a message's toolbar. Not there yet: the native client. | What the two bots below stand on; useful alone for anything that runs for a while. | `progress` block, one kept panel per bot and channel | S |
| 7 | **Music. Built.** A bot that speaks in a voice channel: files of this server, decoded and sent as Opus; its queue in a panel it edits (`bots/music`, on `bots/media`). People attach a file where they name it or name a file of the channel; its buttons Pause/Play, Skip and Stop are pressed, or the same said as words after its name; its panel shows how far along with `since`, and can be kept by whoever looks after the channel. Its commands are `/play`, `/pause`, `/skip`, `/queue`, `/stop`. | Music in a voice channel. | none for clients | L |
| 8 | **Film. Built.** A bot that shares a picture into a voice channel: a file of this server as H.264, with sound (`bots/film`, its own workspace: ffmpeg, OpenH264, libopus). The film is fetched in pieces and checked against its signed hash before ffmpeg sees it; buttons Pause/Play, Back 30 s, On 30 s, Stop, or the same as words; progress with `since`. Its commands are `/play`, `/pause`, `/back`, `/on`, `/stop`. | Watching together. | none for clients | L |
| 9 | **Later, each on its own.** Presses everyone sees and that are counted (polls). A press that carries a number (dragging to a place in a film). Bots that moderate. | | | |

Why this order: steps 1 to 3 are what every bot needs, and after them a bot is already worth
having. The assistant comes before commands because it needs none, and it tries panels, presses
and edits under real use before more is built on them. Music and film come last because their
cost is not in the interface: `core/` has no codec, so a bot that is heard or seen needs an
encoder of its own and a way to read media files, and that is most of steps 7 and 8.

What can go wrong with this plan:

- **Everything is built twice.** The native client is to do what the web client does. Steps 1,
  2 and 5 have the most to draw and so the most to repeat.
- **Steps 7 and 8 may turn out to be one piece of work or three.** Nothing here was measured:
  whether a bot can keep a film's picture and sound together through the server as it is, and
  what a file's decoding costs the machine the bot runs on, is not known until it is tried. A
  spike before step 7 is the cheap way to find out.
- **The assistant is only as private as its operator makes it.** The repository can ship the
  bot; which model it asks, and where that runs, is the operator's choice and their note (§11).

## 10. Open

Each with what this proposal would choose.

1. **Who sees a press?** The bot and the presser only. A public kind, counted like a reaction
   (for polls), can follow; it costs fan-out and a budget of its own.
2. **Does a command show in the channel?** Yes, as one quiet line.
3. **Who adds a bot?** Admins. Not every member.
4. **May a bot moderate?** No, as built: a bot holds no role. A moderating bot acts by signed
   actions like anyone, so it can be allowed later without new protocol.
5. **A bot's own picture?** Allowed, inside the square, in grey.
6. **Step 0 before any protocol?** Yes.

## 11. Three bots, tried on the mock

A bot that plays music, one that shows a film to a voice channel, and one that answers were
drawn on the specimen page with the parts above. What each needed that §2 to §6 do not have:

| | Needed | What it would be |
|---|---|---|
| Music, film | The bot in a voice channel, heard or seen | Nothing new for clients: a bot that may `speak` or `share` there is an occupant like any other, drawn as a square. Each listener sets its volume for themselves, as for a person. The work is in the bot (`core/` has no codec). |
| Music, film | How far along | A block `{k: "progress", at, of, since?}`: with `since` the client counts on by its own clock and the bot sends no edit per second; without it the bar stands still (paused). Drawn in `--text-2`, not the accent. |
| Music, film | A panel that stays in sight | One panel per bot and channel that the bot may keep at the top of the channel's writing ("kept here"), replaced by its edits. Who lets a bot keep one is open. |
| Film | Moving to a place in the film | Not there. A press carries no number, so the mock has "Back 30 s" and "On 30 s". A block to drag would need a press with a value. |
| Answers | An answer that arrives piece by piece | Signed edits, a few a second at most, on the bot's budget; "Stop" is a press. No new frame. |
| Answers | What was read to make an answer | A line the bot states under its answer ("Read 38 messages of #plans, since Monday"). It is the bot's word: the server knows which channels a bot can see, not what it took. |
| Answers | Where the answer is made | A note of whoever added the bot, shown on its card as theirs ("Olivia's note"). Nobody can check it. |

Decided by the principles, not open: the film is a file of this server, played by the bot as a
screen share. A player that fetches from another site in each viewer's client would be code and
traffic from elsewhere (principles 5, and §8).

Open, with what this proposal would choose:

7. **Who may press for everyone** ("Pause for everyone", "Skip")? Whoever may speak in that
   channel; the bot decides, and the panel names who pressed.
8. **May an answering bot read a channel by default?** No: it reads the channels it is listed
   in, and a conversation with it. Its card and the top of its conversation say which.

## 12. The wire of a panel, as it is to be built (step 2)

Fixed here so that server, core and both clients are built to the same thing. Where this and §4
differ, this holds.

Feature `panel` in the server's list. A message's `meta` may carry `ui`, on `send` and on
`edit`, wherever a message carries `meta`:

```
"ui": {"v": 1, "blocks": [ block, … ]}        1 to 6 blocks; no other key; v is the number 1

{"k": "fields",  "rows": [[label, value], …]}                  1 to 8 rows of exactly two texts
{"k": "status",  "state": "idle"|"busy"|"done"|"failed", "text": text}
{"k": "buttons", "items": [{"id": id, "label": label, "tone"?: "danger"}, …]}    1 to 5 items
{"k": "choice",  "id": id, "label": label, "options": [{"id": id, "label": label}, …]}   2 to 12
```

- `label`: 1 to 40 characters. `value` and a status's `text`: 1 to 120. Counted as Unicode
  scalar values; no control character; not white space alone.
- `id`: 1 to 32 of `a-z`, `0-9`, `_`, `-`. Every id of a panel (buttons, choices, options) is
  different from every other.
- At most 2 `buttons` blocks and 2 `choice` blocks in a panel.
- A key that is not named above, in `ui`, a block, an item or an option, is refused; so is a
  kind that is not named above. (`progress` joins in step 6, with a feature of its own.)
- `content` of a message with a panel is not empty: it is what a client shows that draws no
  panel.

**The server** checks all of it in `check_meta`, and that the author is marked a bot now (from
the database, at this request). Refused as `bad_request`: "Invalid panel." or "Only a bot sends
a panel." Nothing else changes: `meta` is stored and passed on byte for byte, as signed.

**The core and the clients** read a panel only from a message whose signature held and whose
author is marked a bot now; when the mark goes, the panels of that member's messages are no
longer drawn, and the text stands. They hold a server to the limits above: a panel that breaks
any of them, or that has a known kind in a wrong form, is not drawn at all (the text alone). A
block of a kind they do not know is left out and the rest drawn; a panel with nothing left is
the text alone. Nothing in a panel is parsed as markup or as a link.

**Drawn** as on the specimen page (`client/src/specimen/Bots.svelte`): fields as a well, status
as one line with its state, buttons riding the bottom edge of the row at `--h-small`, a choice
as a menu. Until presses exist (step 3, feature `press`) buttons and choices are drawn and
cannot be pressed. In the web client: `data-testid` `panel`, `panel-fields`, `panel-status`
(with `data-state`), `panel-buttons`, `panel-button` (with `data-id`), `panel-choice`.

**Decided while building it** (where the above left a question open):

- A label, value or text also holds nothing that turns a line around or breaks it: direction
  overrides and isolates (U+202A–202E, U+2066–2069) and the line and paragraph separators
  (U+2028, U+2029), as the server already keeps them out of topics and file names. Joiners and
  the like stay, for scripts and emoji. Both server and core take this from `proto::panel`.
- A panel's text that is white space only is refused by the check that already holds for every
  message ("Message is empty."); a message whose only other content is files, with an empty
  text, is refused as "Invalid panel.". The core, too, draws no panel beside an empty text.
- "Wherever a message carries `meta`" is a message in a channel or a conversation. An ephemeral
  message carries no panel: its `meta` is files and nothing else, and stays so.
- An edit by someone whose mark was taken away may not keep a panel either: it carries `ui` or
  it does not, and with `ui` it is refused. Without, it is taken and the panel is gone.
- A key twice in `meta` is not refused (every reader here keeps the last); this is Known gap 33
  in `docs/ARCHITECTURE.md`.

## 13. The wire of a press, as built (step 3)

Fixed here so that server, core and both clients are built to the same thing. Where this and §5
differ, this holds.

Feature `press` in the server's list. The signed string, in `proto` (`press_payload`):

```
schatter-press-v1\n{server_id}\n{channel_id}\n{msg_id}\n{button_id}\n{press_id}\n{ts}
```

A button is pressed by its id; a choice by the id of the option chosen (a choice's own id names
nothing that can be pressed). Every field is on one line by its form, so no field can take another's
place.

```
presser                                         server                           bot
  {"t":"press","channel","msg","button",   ─▶   checks (below)            ─▶   {"t":"press","channel","msg",
   "id","ts","sig"}                                                             "button","id","ts","from","sig"}
                                           ◀─   {"t":"press_sent","id","to"}
                                           ◀─   or {"t":"error","code","message","ref": id}
                                                                          ◀─   edit / send (signed, as ever)
```

- `channel`: 1 to 64 of `0-9a-f`. `msg` and `id`: as every message id (`proto::valid_id`, 16 to
  40 letters and digits); `id` is the presser's, new for each press. `button`: a panel id
  (`proto::panel::valid_id`). `ts`: the presser's clock, unix ms, within
  `proto::PRESS_SLACK_MS` (ten minutes) of the server's either way. `sig`: by the presser.
- **The server checks, in this order:** the id's form (else `bad_request` "Invalid press id."); the
  form of channel, message and button (else as not found); the time (`bad_request`); that the
  presser is not timed out; the budget (`presses`: 10 at once, then one a second, the member's,
  shared by their connections and kept across reconnects; `rate_limited`); the signature
  (`bad_signature`); then, from the database at this request, that the presser may view the
  channel or is one of the two of the conversation, the message is there (not deleted) in that
  channel, its author is not the presser and is marked a bot now, and the panel in its stored
  `meta` is sound (§12) and holds `button` as a button or an option. Anything of that is refused
  in one way: `not_found` "Message not found.", so a press learns nothing about what the presser
  may not see. A bot that blocked the presser is not reached (`blocked` "This press cannot be
  delivered.", as for a message). Every attempt that reaches the budget costs a press, found or
  not.
- **Nothing is kept or logged.** The press goes to the connections of the message's author and to
  nobody else (not the presser's other connections, not the channel). `press_sent.to` is how many
  connections took it; 0 means the bot is not connected, and nothing is queued for later.
- **Replays are not refused by the server.** It keeps nothing to know them by, and needs nothing:
  a press the presser sends twice costs their budget twice and reaches the bot twice, and a server
  that hands one in again is something the bot has to cope with anyway. The time bounds a replay
  to ten minutes. **The bot copes:** the Rust core passes on a press once a session, by presser
  and id (`core::press::Seen`, at most 4096, each forgotten once it could no longer be fresh).
- **The core** (`core::press`) passes a `press` on only when the presser's signature holds over
  exactly the fields named, each in the form above (else `Event::Forged`), when it is of now (else
  unreadable), and the first time (else unreadable). Whether the message is the bot's own, in
  that channel, signed, by a member marked a bot now, and its panel holds the button, is
  `State::press`, which says what was pressed (`press::Pressed`: a button, or a choice and its
  option). `Handle::press(channel, msg, button)` signs and sends one, refusing what the server
  would refuse for its form. `press_sent` is passed on as it is; a `to` that is no whole number
  of zero or more leaves the frame unreadable.
- **The clients** offer pressing only where the server lists `press`; without it buttons and
  choices are drawn and cannot be pressed, as in step 2. In the web client: pressing a button,
  or choosing an option (a choice presses on choosing), sends a press; the pressed button (or the
  choice) takes the accent, since it is the person's own, and the one waiting indicator runs on
  it. It ends when the bot's edit of that message, or a new message of the bot in that channel,
  arrives; `to` of 0 ends it at once in "*name* is not connected."; after 15 seconds without an
  answer, and on a refusal, in "No answer from *name*.". One press at a time per panel; the
  others wait. Others see nothing until the bot says something (§10, point 1).

**Decided while building it** (where §5 left a question open):

- The time is held as for an ephemeral message (ten minutes either way), not as for a signed
  action: an action is kept and refused when said twice by its id, a press is kept by nobody.
- A press of one's own message is refused (not found): a bot does not press its own panel.
- A press of a message whose mark was taken away is refused, though the panel is still stored:
  the database decides at the request, as for sending a panel.
- What the server tells the presser is how many connections took the press, not that the bot
  acted on it: only the bot's edit or reply says that.

## 14. Progress and kept panels, as built (step 6)

Fixed here so that server, core and both clients are built to the same thing. Where this and §11
differ, this holds. The numbers are in `proto::panel`, which the server and the core both take.

### 14.1 The `progress` block

Feature `progress` in the server's list. A panel (§12) may carry, besides the kinds of §12:

```
{"k": "progress", "at": n, "of": n, "since"?: ts}          at most one in a panel
```

- `at` and `of` are whole seconds: JSON integers (`3.0`, `"3"` and `-1` are not), `of` from 1 to
  86 400 (a day: a film is a few hours), `at` from 0 to `of`.
- `since`, if there, is a time as the server writes one: an integer of unix milliseconds from 0
  to `MAX_TIME_MS` (`proto`), as `ts` everywhere else.
- No other key. A second `progress` block in one panel is refused.
- **Without `since` the bar stands** at `at` (paused, or a bot that edits as it goes). **With
  `since`, a client counts on by its own clock**: it shows `at + ⌊(now − since) / 1000⌋`, never
  less than `at` (a `since` in the future, or a clock behind, holds the bar at `at`, it never runs
  backwards) and never more than `of` (a `since` far in the past shows the end). It counts in
  64-bit integers, saturating, or in doubles, which hold every number above exactly. A bar at
  `of` asks for no more ticks, and so does one whose `since` lies more than a minute ahead: it
  stands until something else draws it again, so that no timer waits for a date a server made up.
  The bot sends no edit per second (the media spike, finding 9: the
  day's text would not have room); it edits when it pauses, seeks or moves on.
- A client that does not know the kind leaves the block out and draws the rest (§12), so a
  server may hand a panel with progress to old clients: both parsers here, from before this step,
  do so (checked against both as they were before this step). A server from before this step
  refuses the block ("Invalid panel."), as any kind it does not know; a bot asks for the feature
  first. (This server under `--only-features` lists less and takes the block all the same, as
  `docs/ARCHITECTURE.md` → "Versions" has it for every feature.)

**Drawn** as on the specimen page: a thin bar and the two times, `m:ss / m:ss` (`h:mm:ss` from an
hour on), in `--text-2`, never the accent, which says "yours". In the web client one timer
counts for every bar on the page, ticks once a second only while a counting bar is on screen and
the tab is visible. When someone asks for reduced motion the times still move once a second and the
bar does not glide between them. `data-testid="panel-progress"`
with `data-at` (the second shown), `data-of` and `data-running`.

### 14.2 A kept panel

Feature `kept` in the server's list. One message of a bot, with a panel, may be **kept** at the
top of a channel's writing; it shows there in its newest edit, so a bot changes it by editing as
ever.

Kept by a person, never by the bot, by a signed action:

```
act {"k": "keep", "channel": id, "msg": id, "on": true|false}
```

- **Who:** a member who is not marked a bot, not timed out, may view the channel and may manage
  messages there (`manage_messages`; owner, admins, and moderators by default), all decided from
  the database at this request. Whoever may not view the channel is answered as if it were not
  there ("Channel not found."); whoever may view it and not manage messages, or is a bot, is
  refused (`forbidden`).
- **Where:** a text or a voice channel (a voice channel is written in like one); not a
  conversation between two ("Panels are kept in channels only."). Keeping a panel is moderating
  a room; a conversation has nobody to moderate it, and its two people see each message anyway.
- **What:** `on: true` names a message in this channel, not deleted ("Message not found."
  otherwise), whose author is marked a bot now and which carries a panel ("Only a bot's panel is
  kept." otherwise). **One per bot and channel:** keeping another message of the same bot there
  replaces the one kept. **At most 3 per channel** (`proto::panel::MAX_KEPT`): a fourth bot's is
  refused ("A channel keeps at most 3 panels."). `on: false` lets go of that message.
- **What changes nothing tells nobody:** keeping what is kept, or letting go of what is not, is
  confirmed (`acted`) and nothing else: not written, not logged, not broadcast.
- **Logged** like its neighbours, signed, in the audit log, as about the channel: admins read it,
  and moderators who may see the channel.
- **It ends** when the message is deleted (by anyone, a purge included), when an edit takes its
  panel away, when the author's mark goes, when the author leaves or is removed, and when the
  channel is deleted. An ending is not announced: everyone who could see the kept panel saw its
  cause (`deleted`, `purged`, `edited`, `member`, `channel_deleted`) and stops drawing it. Endings
  are not logged; they are the effects of what was.

How a client learns what is kept, bounded and only for who may see it:

```
kept_get {"channel": id}                                     → kept, to this connection
kept     {"channel": id, "messages": [message, …]}          0 to 3, the one kept first first
```

- `kept_get` is a read, on the reading budget, answered to the asking connection. Refused like
  `history` for a channel one may not view, and for a conversation.
- `kept` always carries the whole list of the channel, as messages are carried everywhere (signed
  fields, files, reactions as the reader sees them). It is the answer to `kept_get`, and it goes
  to every connection that may view the channel whenever a `keep` changes the list.
- Not in `ready`: a client asks for the channel it opens, and again after each `ready` and
  reconnect. `ready` does not grow by it.

**The core and the clients** take from `kept` at most 3 messages, only for a channel they know,
only those of that channel whose signature holds, whose author is marked a bot now and whose
panel reads by the rules of §12 and §14.1; the rest is left out (a server can name a person's
message, or a hundred). They keep the list up from `edited` (checked against the author, as in
the log; a version without a panel, or not signed, leaves the list), `deleted`, `purged`, and a
`member` frame that takes the mark away or says the bot is gone.

**Drawn** at the top of the channel's writing, above the list of messages, as on the specimen
page: a tone apart (`--surface-side`), the bot's square and name, "bot" and "kept here", its
text, its panel. It folds to one line (the bot's name and its text) and unfolds again; folded or
not is the reader's, remembered per channel in this browser. The menu of a bot's message with a
panel offers "Keep at the top" and, on the kept one, "Let go", in its toolbar, to whoever may. In
the web client: `data-testid` `kept` (per kept panel, with `data-id`, and the class `folded`),
`kept-fold`, `message-keep`, `message-unkeep`.

**Decided while building it:**

- Who keeps is as proposed: a person who may manage messages there, never a bot (its own or
  another's). The architecture's rule that authority is the database's at each request decides
  it there; nothing about it is remembered from when someone connected.
- Channels only. A conversation between two has nobody who looks after it, and both see each
  message as it comes.
- The table is a row per bot and channel (`kept`, migration 19). Every way of ending one deletes
  its row, and the list is read joined against messages and members, so a row whose reason went
  is never sent even if one way was missed.
- The `kept` frame sent on a change is the same for everyone who may view the channel; it carries
  no reader's view (pings, one's own reactions). `kept_get` answers with it.
- Folding is per channel, not per panel: the reader folds what is kept there, all of it.
## 15. The wire of commands, as built (step 5)

Fixed here so that server, core and both clients are built to the same thing. Where this and §6
differ, this holds. The numbers and the rules for a name and a text are in `proto::command`,
which the server and the Rust core both take; the web client has them in
`client/src/lib/command.ts`.

Feature `commands` in the server's list.

### Declaring

A member marked a bot now (from the database, at this request) sets its list, replacing the
last one:

```
commands_set {ts, commands, sig}          ─▶  server
                                          ◀─  commands_ok {ts}
```

`commands` is a compact JSON string, at most 16 384 bytes, on one line, stored and passed on byte
for byte as signed. `sig` is the bot's signature over

```
schatter-commands-v1\n{server_id}\n{ts}\n{commands}
```

so a client can check that the list is the bot's and not the server's alone. The string is
`proto::commands_payload`.

```
{"v": 1, "list": [command, …]}                              0 to 20 commands; v is the number 1
command: {"name": name, "desc": text, "args"?: [arg, …]}     0 to 4 args; no args = none
arg:     {"name": name, "kind": kind, "need"?: bool, "options"?: [{"id": id, "label": label}, …]}
kind:    "text" | "number" | "member" | "channel" | "choice"
```

- `name` (of a command and of an argument): 1 to 24 of `a-z`, `0-9`. Every command of a list has a
  name of its own; so has every argument of a command.
- `desc`: 1 to 100 characters, by the rule of a panel's text (`proto::panel::valid_text`): no
  control character, nothing that turns the line around or breaks it, not white space alone.
- `options` is there exactly when `kind` is `choice`: 2 to 12, each with an `id` as a panel's id
  (1 to 32 of `a-z0-9_-`) and a `label` as a panel's label (1 to 40 characters); ids differ.
- `need` absent is `false`. A key that is not named above is refused, at any depth.
- `ts` is a time as everywhere (`0` to `proto::MAX_TIME_MS`) and later than the `ts` of the list
  stored now, so that an older list cannot be put back.
- An empty `list` takes the bot's commands away.

**The server** refuses as `bad_request`: "Only a bot declares commands.", "Invalid list of
commands.", "A newer list of commands exists.", and a signature that does not hold as
`bad_signature`. Each `commands_set` that is well formed costs the member's budget `commands` (4 at
once, then one a minute), whatever becomes of it after that. A list that is byte for byte the one stored is not written again
and goes to nobody; either way the sender is answered `commands_ok` with the `ts` it sent. The
list is nobody's but the bot's to change, and goes when the mark goes, when the bot leaves or is
removed. It is told to nobody when set: who wants it asks.

### Asking

```
bot_commands {channel}                    ─▶  server
                                          ◀─  bot_commands {channel, bots: [{bot, ts, commands, sig}, …], more}
```

- `channel` is a channel or a conversation the asker may see now; any other is refused like one
  that is not there ("Channel not found."). The answer lists the members marked a bot now that
  may see that place now (in a conversation: the other one of the two, if marked) and have a list
  that is not empty, each as it signed it. At most 16 bots, by id; `more` says that there were
  more. On the budget `reads`. Never part of `ready`.
- Nothing is pushed when a list changes: a client asks again whenever the palette opens, and once
  when it draws a quiet line in a place whose lists it does not have (to name options by label).

### Running

A command is a message (`send`), in a channel or a conversation, whose `meta` is
`{"cmd": cmd}` and holds nothing else:

```
"cmd": {"bot": user_id, "name": name, "args": {name: value, …}}      args: 0 to 4 entries
```

signed by whoever runs it like every message (`msg2`), with `content` the readable line ("/deploy
staging"), which is what older clients show. No new permission: who may send there may run.

**The server** checks, at this request: the form (`bot` 64 lower-case hex, `name` a name, `args`
an object of names); then, after the signature: `bot` is a member marked a bot now who may see
this place now; its list stored now has a command of that name ("Command not found.",
`not_found`, for all three); every argument is declared, every argument it `need`s is there, and
each value fits its kind:

| kind | value |
|---|---|
| `text` | a string by the rule of a panel's text, 1 to 200 characters |
| `number` | a JSON number, at most 2⁵³ − 1 either side of zero |
| `member` | the id of a member now |
| `channel` | the id of a channel (not a conversation) the sender may see now |
| `choice` | the `id` of one of the argument's options |

else "Invalid command." (`bad_request`); a channel the sender may not see is refused like one
that is not there. A command message cannot be edited ("A command cannot be edited."), neither
into one nor out of one; it can be deleted. An ephemeral message carries no command.

**The bot** receives the message as the message it is. The core gives it a typed view
(`core::command::Run::of`): only of a message whose signature held, whose `meta` is `cmd` alone,
meant for this bot, naming a command of the list the bot declared, with arguments that fit it.

**A client** draws a command message as a command only when its signature held, its author is not
blocked, `cmd.bot` is a member marked a bot now, and `cmd` holds to the form above; otherwise it is
the text alone. In a channel it is one quiet line, "*name* ran deploy staging", made of the
runner's name and the command's name and argument values as plain text, never markup; in a
conversation with the bot it is one's own message, as any. A client checks a declaration's
signature and form before it offers a command; one that does not hold is not offered.

**Decided while building it** (where §6 and §10 point 2 left a question open):

- The text and `cmd` are both the runner's word; nothing holds them to saying the same (as Known
  gap 34 for panels). Clients draw the quiet line from `cmd`, not from the text.
- A command pings nobody: `meta` holds `cmd` alone, no `at`, `re`, `files` or `ui`.
- That a `member` or `channel` value exists is checked by the server when the command is sent;
  the core checks only the form, and a bot that cares asks its `State`.
