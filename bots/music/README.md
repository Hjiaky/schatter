# The music bot

A bot on `schatter-core` (`core/`) and `bots/media` that plays music into
a voice channel: files of this server, decoded here and sent as Opus.

- **Adding music.** Attach a music file to a message that names the bot
  ("@Tuner"), or name a file the channel already has: "@Tuner play
  holiday.ogg" (the whole name, case aside, or a part of it that only one
  file's name holds). Files are fetched from the server and taken only at
  the size and SHA-256 their uploader signed, and when the server says they
  are sound (MP3, Ogg, WAV, FLAC, MP4/M4A, WebM).
- **Where it plays.** Named in a voice channel's own text, it plays there;
  named in a text channel, it plays in the voice channel the person who
  named it is in. It serves one voice channel at a time, and leaves after
  two minutes with nothing to play.
- **Its face** is one message with a panel that it edits: what plays (the
  title from the file's tags, as plain text, else the file's name), who
  added it, what is next, how long the queue is, who did what last, a
  status, how far along the track is, and the buttons "Pause"/"Play",
  "Skip" and "Stop". How far along is counted on by each reader's clock
  (`progress` with `since`), so the panel changes only when what it says
  changes, at most once every two seconds: every edit counts against the
  bot's text of the day. Someone who may manage messages in the channel
  can keep it at the top (a kept panel); the bot does not keep its own.
- **Pause, play on, skip, stop** are its buttons, and also words after its
  name: "@Tuner pause", "@Tuner play", "@Tuner skip", "@Tuner stop", and
  "@Tuner queue" for what waits; and its commands, declared once it is
  marked a bot: `/play` (a file of the channel, or nothing to play on),
  `/pause`, `/skip`, `/queue`, `/stop`. A press, words and a command end in
  the same action (`bot.rs`, `Action`). What
  changes what everyone hears is done for whoever is in that voice call
  and may speak there (not listen-only, not muted by a moderator), and the
  panel names them; anyone else is told so.
- **A pause** is stamped as a pause: the listener's browser plays on after
  it as before, rather than stretching the music to catch up
  (`docs/design/bots-media-spike.md` §5).
- **In the call** it is deafened from the moment it joins: it hears nobody,
  and people arriving all evening do not make the server start its call
  over. When the call breaks or is started over all the same it joins
  again by itself and plays on.

## Running it

```bash
cargo run --release -p schatter-music-bot -- \
  --server https://chat.example.org \
  --invite <code> \
  --key music-bot.key
```

| Option | Environment | Default | What it is |
|---|---|---|---|
| `--server` | `SCHATTER_BOT_SERVER` | (needed) | The server, as people open it. `http://` only for one on this machine. |
| `--key` | `SCHATTER_BOT_KEY` | `music-bot.key` | The bot's key: made on the first start if the file is not there, readable by its owner only, and kept. It *is* the bot. |
| `--invite` | `SCHATTER_BOT_INVITE` | none | An invite code, to join the first time (best an invite for a bot, which marks it). |
| `--name` | `SCHATTER_BOT_NAME` | `Tuner` | The name it joins under when its key is made. |
| `--max-file-mb` | `SCHATTER_MUSIC_MAX_FILE_MB` | 50 | The largest file it takes. |
| `--max-track-min` | `SCHATTER_MUSIC_MAX_TRACK_MIN` | 20 | The longest track it takes. |
| `--queue` | `SCHATTER_MUSIC_QUEUE` | 30 | Tracks that may wait. |
| `--queue-min` | `SCHATTER_MUSIC_QUEUE_MIN` | 180 | How long all waiting tracks may be together. |
| `--queue-mb` | `SCHATTER_MUSIC_QUEUE_MB` | 400 | How large they may be together: they are kept in memory. |
| `--kbit` | `SCHATTER_MUSIC_KBIT` | 128 | Opus bit rate (32 to 256), stereo. |
| `--idle-secs` | `SCHATTER_MUSIC_IDLE_SECS` | 120 | How long it stays in a voice channel with nothing to play. |

Next to the key, in `<key>.server`, it keeps the key of the server it met
first and refuses another at that address later. When the connection goes
it connects again after five seconds; a refusal (no invite, a banned key,
another server) ends it. It writes what happens to standard error.

## What an admin has to do

- **Mark it a bot** (in its menu in the member list), or let it in by an
  invite for a bot, which marks it. The server takes its panel only then.
- **Let it speak** in the voice channels it is to play in (`speak`, on for
  everyone unless a channel's list says otherwise) and **view** them. When
  it may not, it says so in the channel instead of playing.
- Files people attach are held to the server's upload limit
  (`--max-upload-mb`, 25 MB by default), which fits a song (4 to 40 MB);
  the bot's `--max-file-mb` is its own bound on top.

## What it costs

Decoding and resampling a 3-minute track takes about 0.3 s of CPU, and
sending it as Opus under 1 % of one core; the server forwards it like a
voice (measured in `docs/design/bots-media-spike.md` §2). The queue is kept
in memory, up to `--queue-mb`.

## Building

No system library: the music is read by symphonia and resampled by rubato
(pure Rust), and libopus is compiled from its source by its crate (a C
compiler and `cmake` are needed, as for the core's tests).

| Library | Licence |
|---|---|
| symphonia 0.5 (MP3, FLAC, Vorbis, AAC, ALAC, WAV, PCM; MP4, MKV, Ogg) | MPL-2.0 |
| rubato 0.16 | MIT |
| opus 0.4 → libopus 1.x (built from source) | MIT/Apache-2.0 → BSD-3-Clause |

All of them may be used by an AGPL-3.0-or-later program, which this is.

## Tested

`cargo test -p schatter-music-bot` runs the binary against a real server
with a listener on the core in the voice channel (`tests/e2e.rs`): a file
attached where the bot is named is played there, deafened; every frame
arrives, in order, at 50 a second, and it is the file's tone; a pause is
one step in the stamps of at least its length; a press of "Play" plays on;
someone not in the call is told no; the panel says playing, paused and
stopped, with how far along running while it plays and standing while it
is paused; its command `/stop` makes it leave.
Reading, decoding and the words it understands have tests of their own.

In the real web client (`node bots/browser.mjs music FILE`, Chromium, on
one machine over loopback; the report and a screenshot are
`bots/browser-music.{json,png}`): 30 s of an Ogg Vorbis file arrived as
stereo Opus (`stereo=1;useinbandfec=1`), 50 packets a second, none lost.
Halfway the browser pressed the panel's "Pause", and "Play" three seconds
later: across and after the pause Chromium held its jitter buffer at 30 ms
(target 20 ms) and stretched nothing, as the spike found for a pause
stamped as one.
