# The film bot

A bot on `schatter-core` (`core/`) and `bots/media` that shows a film of
this server in a voice channel, as a screen share with sound: `ffmpeg`
decodes the file, OpenH264 encodes the picture (constrained baseline H.264,
the one every browser and the native client take) and libopus the sound in
stereo.

- **Starting a film.** Attach a film (MP4 or WebM) to a message that names
  the bot ("@Reel"), or name a file the channel already has: "@Reel play
  film.mp4". It is fetched from the server in pieces of 4 MB into the
  bot's cache and taken only at the size and SHA-256 its uploader signed,
  and when the server says it is a film; only then does ffmpeg see it. A
  film fetches at the server's pace for downloads (512 MB at once, then
  2 MB/s by default), so a large one takes a while; the panel says how far
  along.
- **Where it shows.** Named in a voice channel's own text, there; named in
  a text channel, in the voice channel of whoever named it. One film at a
  time; a new one replaces the one that shows once it is fetched. People
  in the channel press Watch on its share as on anyone's.
- **Its face** is one message with a panel that it edits: what shows, who
  added it, who did what last, a status, how far along the film is
  (counted on by each reader's clock, so no edit a second), and the
  buttons "Pause"/"Play", "Back 30 s", "On 30 s" and "Stop". A press
  carries no number, so there is no dragging to a place. The same works as
  words after its name: "@Reel pause", "play", "back", "on", "stop", and as
  its commands, declared once it is marked a bot: `/play` (a file of the
  channel, or nothing to play on), `/pause`, `/back`, `/on`, `/stop`. It is
  done for whoever is in that voice call and may speak there (not
  listen-only, not muted by a moderator), and the panel names them.
- **Picture and sound together.** Both are decoded from the same place by
  two ffmpeg processes and sent on one clock; the sound leads and the
  pictures follow it. A pause is stamped as a pause in the sound
  (`send_screen_audio_at`), so the viewers' browsers do not stretch the
  sound after it and drag the picture along. Going back or on starts the
  decoders again at the new place, with a keyframe first.
- **In the call** it is deafened from the moment it joins: people arriving
  all evening do not make the server start its call over, which would end
  the share and everyone's watch. Should the call break all the same it
  joins again by itself and shares again; viewers then press Watch again.

## Running it

```bash
cd bots/film
cargo run --release -- \
  --server https://chat.example.org \
  --invite <code> \
  --key film-bot.key
```

| Option | Environment | Default | What it is |
|---|---|---|---|
| `--server` | `SCHATTER_BOT_SERVER` | (needed) | The server, as people open it. `http://` only for one on this machine. |
| `--key` | `SCHATTER_BOT_KEY` | `film-bot.key` | The bot's key: made on the first start if the file is not there, readable by its owner only, and kept. It *is* the bot. |
| `--invite` | `SCHATTER_BOT_INVITE` | none | An invite code, to join the first time (best an invite for a bot, which marks it). |
| `--name` | `SCHATTER_BOT_NAME` | `Reel` | The name it joins under when its key is made. |
| `--max-file-mb` | `SCHATTER_FILM_MAX_FILE_MB` | 4096 | The largest film it takes. |
| `--cache` | `SCHATTER_FILM_CACHE` | `film-cache` | Where the film that shows is kept (and one being fetched): up to twice the largest film. Emptied of what an earlier run left at start. |
| `--ffmpeg` | `SCHATTER_FILM_FFMPEG` | `ffmpeg` | The ffmpeg to decode with; `ffprobe` is looked for beside it (for the film's length). |
| `--width`, `--height`, `--fps` | `SCHATTER_FILM_WIDTH`, `…_HEIGHT`, `…_FPS` | 1280, 720, 30 | The picture it sends; the film is scaled into it, with bars where the shape differs. |
| `--kbit` | `SCHATTER_FILM_KBIT` | 2500 | The picture's bit rate, held to 80 % of what the server passes on (`limits.screen_mbit`). |
| `--idle-secs` | `SCHATTER_FILM_IDLE_SECS` | 120 | How long it stays in the channel after a film. |

Next to the key, in `<key>.server`, it keeps the key of the server it met
first and refuses another at that address later. When the connection goes
it connects again after five seconds; a refusal ends it. It writes what
happens to standard error.

## What an operator has to know

- **ffmpeg is needed** where the bot runs, with `ffprobe` beside it: a
  dependency of the bot, not of the server. It reads any film people have.
  It is given only files whose bytes were checked against what their
  uploader signed, gets nothing on its standard input, and is killed and
  reaped whenever a film ends, is stopped or is moved in.
- **Films are larger than a server takes by default.** Uploads are held to
  `--max-upload-mb` (25 MB), a member's storage to `--storage-member-mb`
  (500 MB) and a day's uploads to `--upload-daily-mb` (500 MB); a feature
  film is 1 to 4 GB. A server whose people are to show films raises all
  three. The server's cap on a share (`--screen-max-mbit`, 20 by default)
  must be above what the bot sends; the bot keeps under it by itself.
- **CPU, per film that shows** (measured in
  `docs/design/bots-media-spike.md` §3, one core of a 2.3 GHz Xeon):
  854×480 at 30 fps about 40 % of a core, 1280×720 a third to a half,
  1920×1080 three quarters; most of it is decoding, which depends on the
  file. A one-core machine shows one film at 720p.
- **Patents.** H.264 is covered by patents. Cisco pays the royalties only
  for its own OpenH264 binary, downloaded at run time; OpenH264 compiled
  from source, as here (and in `native/`), carries no licence to them.
  Whoever runs or distributes this bot decides whether that matters where
  they are.

## What an admin has to do

- **Mark it a bot** (in its menu in the member list), or let it in by an
  invite for a bot. The server takes its panel only then.
- **Let it `view`, `speak` and `share`** in the voice channels it is to
  show films in (all on for everyone unless a channel's list says
  otherwise). When it may not, it says so in the channel instead.

## Building

Its own workspace (it is excluded from the repository's): OpenH264 is
compiled from its C++ source by its crate, and libopus from C, which needs
a C and C++ compiler and `cmake` and takes a minute the first time; the
server's image and everyone's `cargo test --workspace` do not wait for it.

| Library | Licence |
|---|---|
| openh264 0.9 → OpenH264 (built from source) | BSD-2-Clause |
| opus 0.4 → libopus 1.x (built from source) | MIT/Apache-2.0 → BSD-3-Clause |
| ffmpeg (the program, run as a process) | LGPL-2.1+ or GPL-2+, as it was built |

All of them may be used by an AGPL-3.0-or-later program, which this is.

## Tested

`cd bots/film && cargo test` (needs `ffmpeg` with libx264 and `ffprobe`, to
make the test film) runs the binary against a real server with a watcher
on the core that takes H.264 only, as the native client does
(`tests/e2e.rs`, about 15 s). The test film has a white picture and a
2 kHz beep together every two seconds. Checked: the bot joins deafened;
the picture is the size asked for and every picture after the first
keyframe decodes, none lost; the flash and the beep arrive together
(within 40 ms; measured 0.1 to 0.4 ms); a pause by words is a pause in the
sound's stamps of at least its length, with nothing sent meanwhile; a
press plays on, another goes back 30 s; the panel says showing, paused and
stopped; its command `/stop` makes it leave, and both ffmpeg processes
are gone.

In the real web client (`node bots/browser.mjs film FILE` at the
repository root, Chromium, one machine over loopback, the bot in a release
build; `bots/browser-film.{json,png}`): a 60 s 720p test film shared at
1280×720, H.264 `42e01f` and stereo Opus; of 40 s, 1082 pictures decoded,
none lost or dropped, one freeze (the three-second pause pressed in the
browser, the picture standing still); the screen's sound held at 30 to
38 ms in Chromium's buffer (target 20 ms) before and after the pause, with
nothing stretched. Picture against sound where Chromium shows and plays
them: the white picture 17 ms before the beep (median of 16 marks, −85 to
−7 ms). The same method gave −114 ms for the spike's bot and −83 ms
between two browsers; it carries a bias of its own
(`docs/design/bots-media-spike.md` §3), so what holds is that this is no
further from in sync than a browser's own share.
