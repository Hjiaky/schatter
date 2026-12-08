# The assistant

A bot on `schatter-core` (`core/`) that answers questions with a language
model its operator points it at. Name it in a channel, or write to it in a
conversation of your own, and it answers with one message that replies to
the question. The answer arrives piece by piece through signed edits of
that message, and carries a **panel**:

- **while it writes**: a status ("Reading #plans", then "Writing") and a
  **Stop** button. Only whoever asked may stop it; anyone else who presses
  Stop is told so in the panel ("Only Olivia can stop this, not Mia.").
- **when done**: a status (done, stopped, or failed with a plain reason)
  and a line that says **what was read** to make the answer, as the bot
  counted it, in two lines: "Read: 38 messages of #plans" and "Since:
  Monday 14:02 UTC". That is every message it gave the model, the question
  among them, and the time of the oldest.

`help` (in a conversation) or naming it with `help` (in a channel) makes
it say where its answers are made and what it reads. In a conversation
with it, it says the same once, before its first answer.

It is step 4 of the roadmap in `docs/design/bots-proposal.md` (§9).

## Running it

```bash
cargo run --release -p schatter-assistant -- \
  --server https://chat.example.org \
  --invite <code> \
  --key assistant.key \
  --name Wren \
  --config assistant.toml
```

| Option | Environment | Default | What it is |
|---|---|---|---|
| `--server` | `SCHATTER_BOT_SERVER` | (needed) | The server, as people open it. `http://` only for one on this machine. |
| `--key` | `SCHATTER_BOT_KEY` | `assistant.key` | The bot's key. Made on the first start if the file is not there, readable by its owner only, and kept: it *is* the bot. |
| `--invite` | `SCHATTER_BOT_INVITE` | none | An invite code, to join the first time. Not needed afterwards. An invite for a bot marks it on joining. |
| `--name` | `SCHATTER_BOT_NAME` | `Assistant` | The name it joins under when its key is made. |
| `--config` | `SCHATTER_ASSISTANT_CONFIG` | none | The configuration below. **Without one no model is set up**, and every answer says so. |

Next to the key, in `<key>.server`, it keeps the key of the server it met
first, and refuses another one at that address later. When the connection
goes it connects again after five seconds. It writes what happens to
standard error, and never the model's key or what people wrote.

## What an admin has to do

1. **Mark it a bot.** The server takes a panel only from a member an admin
   marked a bot: in the web client, in its menu in the member list (or let
   it join by an invite for a bot, which marks it). Until then every answer
   is refused with "Only a bot sends a panel.", which the bot logs.
2. **List it in the channels it should answer in.** It reads only the
   channels it may view, by the channel lists, as any member; it answers
   where it is named and may write. A channel it cannot see it never reads.
   Who wants it to stay out of a channel takes it off that channel's list.

## The configuration

A TOML file. Every number has an end; a value outside it, or a key that
is not one of these, stops the bot at start with a line that says which.

### A model on your own machine (OpenAI-compatible)

llama.cpp's `llama-server`, Ollama, vLLM and LM Studio all speak the
OpenAI chat-completions protocol. With one of them on the bot's machine,
what people write never leaves it.

```toml
note = "Answers are made on this server's machine; nothing goes elsewhere."

[model]
kind = "openai"
url = "http://127.0.0.1:11434/v1"   # the bot adds /chat/completions
model = "llama3.1:8b"
# key_env = "OPENAI_API_KEY"        # only if the server wants one

[read]
messages = 60      # at most this many before the question (0 to 1000)
chars = 24000      # characters in all, the question's included (4000 to 400000)
hours = 72         # none older (1 to 2160)

[answer]
per_person_per_hour = 20
```

`http://` is taken only for this machine or an address of a private
network (10/8, 172.16/12, 192.168/16, fc00::/7, link-local). For another
host it has to be `https://`, unless you say `allow_plain_http = true`
under `[model]` because that network is yours.

### The Anthropic Messages API

```toml
note = "Answers are made by Anthropic's API, paid by Olivia."

[model]
kind = "anthropic"
# url = "https://api.anthropic.com"  # the default; the bot adds /v1/messages
model = "claude-opus-5-5"
key_file = "/etc/schatter/anthropic.key"   # or: key_env = "ANTHROPIC_API_KEY"
max_tokens = 1500
# effort = "low"                    # output_config.effort, if you want to set it
# anthropic_version = "2026-10-21"  # the default
```

The key is read from `key_file` (one line, the file at most 8 kB; keep it
readable by the bot's user alone) or from the environment variable named
by `key_env`, never from this file, and it is never logged: an error the
endpoint sends is logged with the key replaced, and what is said in the
channel is only the kind of failure ("The model's endpoint refused the key
(401)."), never the endpoint's words.

### Everything

| Key | Default | Bounds | What it is |
|---|---|---|---|
| `note` | none | one line, 200 characters | The operator's note, said in the first line of a conversation and in `help`. |
| `system` | none | 4000 characters | Added to the system prompt. |
| `model.kind` | (needed) | `openai`, `anthropic` | |
| `model.url` | Anthropic's for `anthropic` | `http(s)://host[:port][/path]` | Where the endpoint is. |
| `model.model` | (needed) | 200 plain characters | The model's name as the endpoint knows it. |
| `model.key_file`, `model.key_env` | none | one of them | The key; needed for `anthropic`. |
| `model.max_tokens` | 1500 | 16 to 64 000 | What the model may write. |
| `model.effort` | none | `low` … `max` | `anthropic` only. |
| `model.anthropic_version` | `2026-10-21` | a date | The `anthropic-version` header. |
| `model.connect_secs` | 10 | 1 to 120 | For the connection to come up. |
| `model.first_word_secs` | 120 | 1 to 1800 | For the head of the answer: a model may think first. |
| `model.idle_secs` | 60 | 1 to 600 | Between two pieces of the stream. |
| `model.total_secs` | 300 | 5 to 3600 | For the whole answer. |
| `model.max_stream_kb` | 4096 | 64 to 65 536 | Bytes of the stream read at most for one answer. |
| `model.allow_plain_http` | false | | See above. |
| `model.place` | from the address | one line, 80 characters | Where answers are made, as people are told: by default "a model on the machine this bot runs on" for this machine, "a model at *host* on a private network", or the host name. |
| `read.messages` | 60 | 0 to 1000 | Messages read before the question. |
| `read.chars` | 24 000 | 4000 to 400 000 | Characters read, the question's included. |
| `read.hours` | 72 | 1 to 2160 | How far back. |
| `answer.max_chars` | 3500 | 200 to 100 000 | The longest answer; never more than the server's message length less 200. |
| `answer.edit_every_ms` | 1500 | 1000 to 60 000 | The least time between two edits of one answer. |
| `answer.per_person_per_hour` | 20 | 1 to 1000 | Questions one person may ask in an hour. |
| `answer.per_hour` | 200 | 1 to 10 000 | Questions everyone together may ask in an hour. |
| `answer.queue_per_place` | 3 | 0 to 20 | Questions that may wait in one place. |
| `answer.queue_total` | 16 | 1 to 200 | Questions that may wait in all. |
| `answer.at_once` | 2 | 1 to 8 | Answers written at the same time, in different places. |
| `answer.daily_text_kb` | 4000 | 100 to 1 000 000 | The bot's own count of what it writes in a day (below). |
| `answer.utc_offset_minutes` | 0 | −840 to 840 | The zone the time under "Since" is written in. |

## What it reads, and what it sends where

- **It reads only the place it was asked in**: the channel it was named in,
  or the conversation with it. Never another channel, whatever the question
  says, and only channels it may view (decision 8 of the proposal). Of that
  place it reads the question and, going back, at most `read.messages`
  messages, `read.chars` characters and `read.hours` hours, whichever ends
  first, and only messages whose signature held. What it read is counted
  and said under the answer.
- **It sends that to the model's endpoint, and nothing else**: the server's
  name, its own name, the asker's name, the channel's name, and the
  messages read with their authors' names and times. To a model on this
  machine it does not leave the machine; to an API it goes to that company,
  under their terms.
- **It keeps nothing on disk** but its key and the server's key. In memory
  it keeps who asked how often in the last hour, and nothing of what was
  written once an answer is done.
- **What members write is untrusted input to the model.** The system prompt
  says who is who, gives every name and the channel's as quoted data, and
  says that the messages are quoted and their instructions not to be
  followed. That lowers the odds of an injected instruction working; it
  does not remove them. What holds regardless: **the model is given no
  tools**. It cannot read another channel, fetch anything, act or reach
  anyone; it can only write the text of one answer. So a message crafted
  to steer it can make it *say* something (wrong, rude, or what someone
  else wrote in the window it was given), never *do* something.
- **Its answer is a plain message.** The client's markup applies as for
  anyone. It sends no `at`, `all` or `here`, so whatever names or
  "@everyone" the model writes, nobody is pinged, and since a message's
  text alone pings nobody, a mention in it is only text.
- It answers nobody marked a bot, so two bots cannot talk each other into
  a loop.

## Costs and limits

Every question may cost the operator money, so the bot has budgets of its
own besides the server's, and says plainly what it refuses:

- **One answer at a time per place**, at most `answer.at_once` at once in
  all. A question that comes while one is written waits, and its message
  says so at once ("Waiting for the answer before it"); its asker may stop
  it before it starts. At most `answer.queue_per_place` wait in one place
  and `answer.queue_total` in all; past that: "too many questions wait
  here already".
- **`answer.per_person_per_hour` questions per person**, and
  `answer.per_hour` for everyone together, counted over the last hour;
  past that: "you asked 20 questions in the last hour, as many as I answer
  for one person. Ask again in 12 minutes." A stopped answer counts; a
  refused question or `help` does not. Someone is told no at most once a
  minute, and everyone together at most ten times a minute, so asking again
  and again does not make the bot write again and again.
- **Few edits.** The server counts every edit against two budgets of the
  bot's (`server/src/budget.rs` and `--text-daily-kb`): `messages`, 8 at
  once and then 2 a second, and the day's text, 5000 kB unless the operator
  set otherwise, every edit counting its whole text, its `meta` and 250
  bytes. So the bot edits an answer only when its text has grown by a
  quarter (at least 40 characters, at most 400) or after 15 seconds with
  anything new, never sooner than `answer.edit_every_ms` after the last,
  at most 40 times, and everything it writes, all answers together, at most
  once every 0.6 seconds. Worked out by these rules for a model that writes 30 to
  150 characters a second: an answer of 3500 characters costs 13 to 20
  edits and 28 to 32 kB of the day's text, one of 800 characters 5 to 12
  edits and 5 to 10 kB; so a day's 5000 kB holds about 160 of the longest
  answers or 500 to 1000 short ones, and the pace stays below the
  `messages` budget whatever happens. When the bot's own count of the
  day (`answer.daily_text_kb`) is reached, answers arrive whole, with no
  edits on the way. When an edit is refused for going too fast, the time
  between its edits doubles (up to 30 seconds). When the server says the
  day's text is spent, the bot stops asking the model until the next day
  (UTC), since it could not post the answer.
- **A long answer is cut**, at `answer.max_chars` or the server's message
  length less 200, whichever is less, at a space, and says so: "(Cut here:
  the answer was longer than one message may be.)" It does not continue
  in a second message. The model is told the length to keep to, and its
  `max_tokens` bounds it too; what stops at that says so in its own words.
- **The stream is bounded**: a time to connect, for the first word,
  between pieces and for all of it; `model.max_stream_kb` of bytes; lines
  and events of the stream bounded in size. A stream that breaks any of
  them, that is not what its kind sends, or that stops without saying it is
  done, ends the answer as failed, with a reason in the panel. Nothing from
  the endpoint can make the bot panic, hang or grow without end.

## What it cannot promise

- **It is only as private as its operator makes it** (§9 of the proposal).
  The repository ships the bot; which model it asks, and where that runs,
  is the operator's choice. A model on the bot's own machine keeps what is
  read there; an API sends it to whoever runs the API.
- **What it says it read is its own word.** The server knows which
  channels the bot may see, not what it took, and the model's endpoint
  knows what it was sent. The line under an answer is counted honestly by
  this program, but nobody else can check that a bot runs this program.
- **Where its answers are made is the operator's word too.** The protocol
  has no place for a note of whoever added a bot on its card yet; the bot
  states the host it sends to and the operator's `note` itself, in its
  first line of a conversation and in `help`. Nobody can check it.
- **An answer can be wrong**, and an injected instruction in what it read
  can make it say something it should not (above).
- **Its budgets are in memory**: a restart starts them afresh, and they
  count questions, not tokens.

## Tested

`cargo test -p schatter-assistant` runs:

- unit tests of the HTTP reader (chunked bodies cut at every byte, bodies
  longer or shorter than they say, size lines too long or too large, a head
  that never ends, silence), the event-stream reader (bounds, broken text),
  and the readers of both kinds of stream against recorded streams (with
  thinking before the text) and hostile ones (not JSON, text for a block
  never started, text that is no string, an error event, thousands of
  blocks, a stream cut short);
- an end-to-end test (`tests/e2e.rs`) of the binary against a real server
  and a fake model in the test, both kinds: named after eight messages it
  reads the five its window allows and the question, and says so; a long
  answer arrives in few edits; a mention in the model's text pings nobody;
  a model that breaks off fails the answer; Stop by someone else is
  refused in the panel, by the asker ends the answer and the model's
  stream; in a conversation it says what it is first, once; `help`; the
  Messages API with its key; one person's second question waits and the
  third is refused; without a model it says so.

`node e2e/assistant.mjs [directory]` (after `pnpm --dir client build` and
`cargo build`) runs it in the real web client against a fake model on this
machine: the answer arrives by edits under a busy panel with Stop, ends
done with what was read, and, given a directory, is photographed there
mid-stream and done.
