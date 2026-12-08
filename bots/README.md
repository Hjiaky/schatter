# Bots

Programs on `schatter-core` (`core/`) that are members of a server, marked a
bot by an admin (`docs/ARCHITECTURE.md` → "Bots"). Each has a README.

| | What it is |
|---|---|
| `example/` | How a bot stands on the core: a panel, presses, commands. |
| `assistant/` | Answers when named, by a model its operator points it at. |
| `media/` | A library, not a bot: what a bot that plays into a voice channel stands on (a seat that rejoins deafened, a clock that does not drift, decoding ahead, files fetched and checked against their signed hash). |
| `music/` | Plays music files of the server into a voice channel. |
| `film/` | Shows a film of the server in a voice channel as a screen share with sound. Its own workspace (OpenH264 is built from C++); needs ffmpeg. |

## `browser.mjs`: the media bots in the real web client

```bash
pnpm --dir client build && cargo build            # the server and the music bot
(cd bots/film && cargo build --release)           # for the film
node bots/browser.mjs music song.ogg --seconds 30
node bots/browser.mjs film film.mp4 --seconds 40  # a film with a white picture and a beep together, as spikes/media/make-media.sh makes
```

It starts a server, claims it in Chromium, joins the voice channel there,
lets the bot in by an invite for a bot, uploads the file and names the bot
with it; halfway it presses the panel's "Pause", three seconds later
"Play". Every second it reads Chromium's statistics of the bot's tracks
(`getStats`); for a film it also catches where Chromium shows the white
picture and plays the beep (`spikes/media/measure.mjs`, a method with a
bias of its own). It prints one JSON report.

What it measured, kept as `browser-music.json`, `browser-film.json` and the
screenshots `browser-music.png`, `browser-film.png` (one machine, loopback,
2026-12-08):

- **Music**, 30 s of Ogg Vorbis: stereo Opus, 50 packets a second, none
  lost; across and after the 3 s pause Chromium held its jitter buffer at
  30 ms (target 20 ms) and stretched nothing.
- **Film**, a 720p test film for 40 s: H.264 `42e01f` at 1280×720 with
  stereo Opus, 1082 pictures decoded, none lost or dropped, one freeze (the
  pause); the screen's sound at 30 to 38 ms in Chromium's buffer before and
  after the pause; the white picture shown 17 ms before the beep is played
  (median of 16 marks). The same method gave −114 ms for the spike's bot
  and −83 ms between two browsers (`docs/design/bots-media-spike.md` §3).
