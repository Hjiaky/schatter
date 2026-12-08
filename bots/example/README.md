# The example bot

A small bot on `schatter-core` (`core/`), to show how a bot stands on it.
It connects to a server with a key of its own, joins by an invite the
first time, and when someone names it in a channel (mentions it) it
answers with a message that carries a **panel**: two fields (who asked,
and where), a status, two buttons and a choice. A second later it edits
the answer, and the status goes from busy to done.

Where the server lists `press`, the buttons and the choice can be
pressed, and each press edits the panel and names who pressed it:

- **Again** makes it busy again for a second.
- **Stop** stops it ("Stopped by *name*") and puts **Undo** in its place.
  Only whoever stopped it may undo that; anyone else who presses Undo is
  told so in the panel. This is how a bot checks who pressed: the core
  has checked the presser's signature, and the press names them.
- **Size** (the choice) says which size was chosen, and by whom.

A press for a panel that is not the bot's own, or that it sent before it
last connected, is left alone. What a panel may hold is §12 of
`docs/design/bots-proposal.md`, a press §13.

## Commands

Once an admin has marked it a bot, it declares two commands (feature
`commands`, §15 of the proposal), and answers each run with a panel:

| Command | Arguments | Answer |
|---|---|---|
| `/deploy` | `target`: Staging or Live, needed; `who`: a member | "Deployed to Live for *who* (not really).", with both as fields |
| `/roll` | `sides`: a number, 6 unless given | "*name* rolled 4 of 6.", with both as fields |

In the web client, `/` at the start of an empty composer opens the
palette with them. A run the server finds does not fit (an option that
is none, a member who is none) is refused there and never reaches the
bot; the core gives the bot only runs that fit what it declared
(`Run::of`).

## Running it

```bash
cargo run -p schatter-example-bot -- \
  --server https://chat.example.org \
  --invite <code> \
  --key example-bot.key
```

| Option | Environment | Default | What it is |
|---|---|---|---|
| `--server` | `SCHATTER_BOT_SERVER` | (needed) | The server, as people open it. `http://` only for one on this machine. |
| `--key` | `SCHATTER_BOT_KEY` | `example-bot.key` | The bot's key. Made on the first start if the file is not there, readable by its owner only, and kept: it *is* the bot. The file is the one the web client exports, so the same identity can be opened there. |
| `--invite` | `SCHATTER_BOT_INVITE` | none | An invite code, to join the first time. Not needed afterwards. |
| `--name` | `SCHATTER_BOT_NAME` | `Example` | The name it joins under when its key is made (it is kept in the key file). |

Next to the key, in `<key>.server`, it keeps the key of the server it
met first, and refuses another one at that address later (delete the
file if the server was really replaced). When the connection goes, it
connects again after five seconds; a refusal (no invite, a banned key,
another server) ends it. It writes what happens to standard error.

## An admin has to say it is a bot

A server takes a panel only from a member an admin marked a bot (feature
`bot`): in the web client, in the bot's menu in the member list. Until
then the server refuses each answer with "Only a bot sends a panel.", and
the bot says so on standard error. Who leaves and joins again loses the
mark, as with a role.

## Tested

`cargo test -p schatter-example-bot` runs the binary against a real
server (`tests/e2e.rs`): it joins by an invite, is marked, answers when
named, changes its answer, is pressed (each button and the choice, and an
Undo by someone who did not stop it, which it refuses), and comes back
with its key without an invite; and, marked, it declares its two commands
and answers a run of each with a panel, while a run that does not fit is
refused by the server.
