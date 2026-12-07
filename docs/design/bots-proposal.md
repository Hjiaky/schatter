# Design: bots (proposal)

Status: **proposal; a mock is on the specimen page** (`client/src/specimen/Bots.svelte`, with
made-up data and no protocol). Nothing else is built. Written 2026-12-07 against commit `53fb4a3`. Every frame,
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
- **A bot holds no role above `regular`** in the first version: an action that would make a bot
  a moderator is refused, and so is marking a moderator as a bot. Open (§10).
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

Server settings → **Bots** (admins): the list with each bot's square, who added it, what it
reads; "Add a bot" takes a public key or makes an invite that marks whoever joins by it; remove.
Limiting a bot to channels is the channel settings that exist, reached from here.

For whoever writes one: an example bot on `core/` in this repository, that answers a command
with a panel and a press with an edit, and is what the end-to-end tests run against.

## 8. What is left out, on purpose

- **Code from a bot**, in any form: web views, scripts, styles. Something richer than a panel
  goes the way games went: a module that ships with the client.
- **A keyboard under the composer**, and anything else that changes the person's controls.
- **Inline mode** (calling a bot from any conversation it is not in).
- **Payments.**
- **Pictures in panels.** A bot attaches files like anyone.

## 9. Steps

Each is usable alone. From step 1 on, each brings its tests where a client misbehaves
(`server/tests/protocol.rs`), where a server does (`core/tests/hostile.rs`, a line in
`core/tests/damaged.rs`), and what a hostile server can make the page draw (`e2e/render.mjs`).

| | What | Protocol |
|---|---|---|
| 0 | Every part of §3 to §6 on the specimen page, with made-up data. The look is judged before anything is fixed. | none |
| 1 | The mark, the square, the section in the member list, the card. | feature `bot`, one action |
| 2 | Panels, shown. Buttons are drawn and do nothing yet. | `meta.ui`, checked |
| 3 | Presses. | feature `press`, one signed string, a budget |
| 4 | Commands and the palette. | declared commands, `meta.cmd` |
| 5 | The example bot; the native client draws and does all of it. | none |

The native client is the largest cost not visible in this table: it is to do what the web client
does, so every step has a second half there.

## 10. Open

Each with what this proposal would choose.

1. **Who sees a press?** The bot and the presser only. A public kind, counted like a reaction
   (for polls), can follow; it costs fan-out and a budget of its own.
2. **Does a command show in the channel?** Yes, as one quiet line.
3. **Who adds a bot?** Admins. Not every member.
4. **May a bot moderate?** Not in the first version. A moderating bot acts by signed actions
   like anyone, so it can be allowed later without new protocol.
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
