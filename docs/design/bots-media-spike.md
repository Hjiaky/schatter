# Design: a bot heard and seen in a voice channel (spike)

Status: **a spike, done** (2026-12-08, against commit `fa4546a`). It answers, by running code, the
question `docs/design/bots-proposal.md` §9 left open before steps 7 (music) and 8 (film): can a
program on `core/` be heard and seen through the server as it is, and what does that cost? The
code is `spikes/media/` (its own workspace; how to run it is in its README). Nothing under
`core/`, `server/`, `client/` or `native/` was changed.

Every number below was measured on one machine (4 cores of an Intel Xeon at 2.3 GHz, Linux), with
the server, the bot, the listeners and Chromium on the same host, over loopback. **Nothing here
was measured over a real network**, with loss, with more than two receivers, in Firefox or
Safari, or in the native client itself (only a model of it, below). What was read and not run is
said so where it stands.

## 0. In short

- **Music works as the core and server are.** A bot on the core decodes a file, encodes Opus and
  sends it as its voice; another program on the core receives every frame, byte for byte, in
  order, 1.3 ms later (p99 2.3 ms), with no drift over 5 minutes. Chromium playing it in the web
  client lost nothing and concealed nothing. The bot costs under 1 % of a core.
- **A film works too, with one thing to add to the core.** Picture (H.264) and sound (Opus) sent
  as a screen share arrive together at a core watcher (the flash and the beep of the test film
  0.1 ms apart, median) and play in Chromium with no frame dropped or frozen. A 720p film costs
  about a third of a core to decode and encode. What the core lacks is a way to stamp the
  screen's sound across a pause: after a pause of half a second, Chromium stretches the sound
  half a second late and drags the picture after it, for some 20 s.
- **What a running bot hits**: after about 106 people have arrived in its channel the server
  starts its call over (`renegotiate`), which ends a film for every viewer; the server's cap on a
  share's bit rate drops packets silently; a film is far larger than the files a server takes by
  default.
- **Steps 7 and 8 are not one piece of work and not three large ones**: a small change in the
  core, a small one in the server, a media runtime both bots share, and two thin bots on top.
  Section 7.

## 1. What was built

`spikes/media/src` (Rust, about 1500 lines):

- **`server.rs`**: starts the server binary (`target/release/schatter`) on a port of its own, as
  `e2e/common.mjs` does; claims it; lets in a bot that the owner then marks as one
  (`{"k":"bot",…}`), and a listener.
- **`music`**: symphonia reads the file (MP3, FLAC and Vorbis were tried), rubato resamples
  44.1 → 48 kHz, libopus encodes stereo at 128 kbit/s in 20 ms frames on a thread of its own,
  ahead into a queue of 1 s; the bot hands one frame to `Call::send_voice` every 20 ms on an
  absolute schedule (or `send_voice_at` after a pause). The listener is a second session with a
  `Call` that keeps the bot's voice.
- **`film`**: the bot joins with H.264 only (as the native client), starts a share with sound,
  and two `ffmpeg` processes decode the file (pictures scaled, sound as 48 kHz stereo f32).
  OpenH264 (the `openh264` crate, compiled from source, as `native/` does; constrained baseline,
  the only H.264 the core sends) encodes on a thread of its own at most 3 pictures ahead, so that
  a keyframe the server asks for comes with the next picture; libopus encodes the sound. Pictures
  and sound go out on one clock with `send_screen_video` and `send_screen_audio`. The watcher (a
  session with a `Call`, H.264 only) watches the share and decodes both with OpenH264 and libopus.
- **Measured** on one clock (one process): when each frame was handed to the bot's core and when
  it came out of the listener's; whether its bytes are the same; loss, order, latency, RFC 3550
  jitter, drift (a fit of latency against time); CPU of the encoding threads
  (`CLOCK_THREAD_CPUTIME_ID`), of the ffmpeg processes and of the server (`/proc`).
  `native_model` replays the arrival times through the native client's decode budget
  (`native/src/net.rs`, `AudioBudget`) and jitter queue (`native/crates/audio/src/mixer.rs`): a
  model of the client, not the client.
- **The test film** (`make-media.sh`): 3 minutes, 1920×1080 at 30 fps, H.264 High at 6 Mbit/s and
  AAC, a moving test picture with grain, and every 2 s one white picture together with 40 ms of a
  2 kHz beep. These marks show whether picture and sound stay together.
- **`browser.mjs`** (Playwright): the real web client in Chromium joins the channel (and watches
  the share), the bot plays, and Chromium's own statistics of the bot's tracks are read every
  second (`getStats`). For a film it also notes when Chromium is to show each white picture
  (`requestVideoFrameCallback`) and when the beep is played (in the audio graph).
  **`control.mjs`** measures the same marks between two browsers, through the web client's own
  screen share, because the method has a bias of its own.
- **`churn`**: the bot sits in the channel while others join and leave.

## 2. Question 1: is the bot heard?

Yes. Measured:

| Run | Sent | Got | Lost | Out of order | Bytes differ | Latency p50 / p99 / max | Drift | Jitter (RFC 3550) |
|---|---|---|---|---|---|---|---|---|
| 300 s, FLAC, core listener | 15 000 | 15 000 | 0 | 0 | 0 | 1.26 / 2.31 / 4.46 ms | −0.006 ms/min | 0.46 ms |
| 60 s, Ogg Vorbis, two pauses | 3 000 | 3 000 | 0 | 0 | 0 | 1.29 / 2.33 / 2.61 ms | 0.001 ms/min | 0.52 ms |
| 90 s, Chromium (web client) | 4 500 packets | 4 500 | 0 | | | | | |

- **It is the music.** What the core listener decoded (20 s) correlates with the source file at
  0.995 (20 dB against the source, after MP3 and Opus).
- **Pacing.** A frame left the bot at most 3.9 ms after its time (p99 1.5 ms), from a tokio timer
  on an absolute schedule. Nothing accumulates: the drift is nil over 5 minutes.
- **Chromium** negotiated `opus … stereo=1;useinbandfec=1`, two channels: the bot's stereo
  arrives as stereo. Its jitter buffer held 15 to 37 ms; nothing was concealed while the bot sent.
- **The native client (model)**: no underrun, nothing dropped by its decode budget or cut from a
  full queue, the queue at most 70 ms.
- **Cost.** Encoding 128 kbit/s stereo Opus: 0.86 % of one core. Reading and resampling 3
  minutes of FLAC, MP3 or Vorbis: 0.3 s of CPU. The server: 2 s of CPU in 5 minutes, start
  included.

## 3. Question 2: is the film seen, and heard with it?

Yes. 1280×720 at 30 fps, 2.5 Mbit/s, 60 s, measured:

- **Core watcher**: 1801 pictures of 1801, all decoded, none out of order; 3000 frames of sound of
  3000, bytes the same. Picture latency p50 1.6 ms, p99 4.9 ms. **The flash and the beep arrive
  0.06 ms apart** (median; −3.9 to +1.3 ms over 30 marks): the server keeps picture and sound
  together. That follows from how it forwards (each packet on arrival, `server/src/voice.rs`,
  read): it holds them together exactly as well as the bot sends them together.
- **Chromium (web client)**: 1800 pictures decoded, 0 dropped, 0 freezes, 0 packets lost,
  `H264 profile-level-id=42e01f;packetization-mode=1`, 1280×720 at 30 fps, sound stereo Opus. The
  bot is drawn as a square in the channel and under "Bots" (`spikes/media/screenshot.png`).
- **In Chromium, picture against sound**: the white picture was to be shown **114 ms before** the
  beep played (median of 20 marks, −133 to −65 ms; another run 118 ms). The same method between
  two browsers (`control.mjs`) gives **83 ms** (−107 to −58 ms). The method carries a bias of the
  audio graph's buffers that was not measured, so the honest reading is: **the bot's film is
  about 30 ms further from in-sync than a browser's share, in the same direction**, and the
  absolute number is not known. Chromium's statistics agree with the direction: it held the bot's
  screen sound 70 to 110 ms (its target) where it held a browser's 20 to 40 ms. Chromium does
  synchronise the two (it dragged the picture's delay along with the sound's in the pause run,
  §5). Why its target for the bot's sound is higher was not found; that the bot sends sound
  without pause (music) where a browser's share stops sending in silence (DTX) is a guess.

**Cost on this machine**, ffmpeg decoding the 1080p H.264 High source (scaling included), OpenH264
encoding at complexity Medium on one thread:

| Out | Bit rate | ffmpeg (decode) | OpenH264 (encode) | ms per picture p50 / p99 | Largest picture |
|---|---|---|---|---|---|
| 854×480 @30 | 1.2 Mbit/s | 29 % of a core | 9 % | 2.9 / 6.7 | 15 kB |
| 1280×720 @30 | 2.5 Mbit/s | 22–31 % | 11–20 % (three runs) | 3.0–5.9 / 7–18 | 31 kB |
| 1920×1080 @30 | 5 Mbit/s | 28 % | 42 % | 12.3 / 31.6 | 193 kB |

Sound adds 1 %. So **a 720p film is about a third to half of one core**, a 1080p film three
quarters; the decoding depends on the file, not on what is sent. The server stays at about 1 % of
a core per share with one viewer (CPU of the whole run).

**What the forwarding allows** (read in `server/src/voice.rs`, the cap tried):

- **Bit rate**: one share is held to `--screen-max-mbit` (default 20) by a token bucket with one
  second of burst, per track; voice and a screen's sound to 80 kB/s each, 64 bytes counted per
  packet (640 kbit/s: Opus at its highest fits). Over the cap packets are **dropped silently**.
  Tried with the server at 2 Mbit/s and a 2.5 Mbit/s film: 339 pictures of 901 arrived, 241 did
  not decode, the watcher asked for 19 keyframes, the sound was untouched. The bot learns of it
  only from keyframe requests. The cap is in `ready` (`limits.screen_mbit`, which the core reads):
  a bot has to stay under it by itself.
- **Keyframes**: on a new viewer the server asks the sharer (seen: one request per new watcher);
  viewers' requests are passed on, rationed per viewer (2 to 30 s). OpenH264 makes an IDR at
  every cut on its own (31 in 60 s with a flash every 2 s; `--gop` adds one every N pictures).
- **Retransmission** of lost video packets (NACK), none for sound. **No simulcast, no
  transcoding**: every viewer gets the one stream, in the one codec. Only H.264 in its
  constrained baseline reaches the native client (it takes nothing else, and the core sends no
  other H.264); a VP8 film would be seen in browsers only.
- **No feedback of a viewer's bandwidth** reaches the bot (the core exposes none). A browser
  sharer adapts to its own uplink only, so this is no worse than a person's share.

## 4. Question 3: what the bot must be allowed, and what it runs into

**Permissions** (read in `server/src/app.rs`, `ws.rs`): joining a voice channel takes `view`;
being heard takes `speak`; a share takes `share` **and** `speak`; nobody silenced (timed out,
gagged, listen-only) may share. All but `mention_everyone` and `manage_messages` are on for
everyone unless a channel's lists say otherwise. **A bot is treated like anyone in voice**: the
mark appears nowhere in `server/src/voice.rs` or in the voice paths of `app.rs`/`ws.rs`; the web
client only draws it (`VoiceStage.svelte`, `Sidebar.svelte`). The spike's bot was marked and
joined, spoke and shared like a member (run).

**Budgets** (`server/src/budget.rs`, read; the member's, across connections):

| Budget | Size | What a media bot does with it |
|---|---|---|
| `voice` | 10 at once, then 1 per 10 s | Joining and every `screen_start`. Rejoining after `renegotiate` and starting the share again cost two. Fine, unless a film bot starts a new share for each film or each seek: it should keep one share running and change what it sends. |
| `voice_state` | 10, then 2/s | Muting to show "paused". Fine. |
| `voice_signal` | 30, then 5/s | Watching; a bot watches nothing. |
| `messages` | 8, then 2/s | Its panel and answers. Fine. |
| `--text-daily-kb` | 5000 kB a day, edits included | **A panel edited every second is about 86 MB a day** for 1 kB: it runs out in an hour and a half. The `progress` block with `since` (proposal §11) is needed, not optional: a bot edits its panel when a track changes, not to move a bar. |
| `download_bytes` | 512 MB at once, then 2 MB/s | Fetching a file of the server: a 6 Mbit/s film streams at 0.75 MB/s. Fine. |
| `--max-upload-mb`, `--storage-member-mb`, `--upload-daily-mb` | 25 MB, 500 MB, 500 MB | **A film does not fit**: the 3-minute test film is 139 MB; a feature film 1 to 4 GB. A film bot that plays "files of this server" needs an operator to raise all three, or files placed beside the bot instead. Music fits (a 4-minute track is 4 to 40 MB). |

And in the voice engine (read; the churn measured):

- **The bot's call is started over after about a hundred arrivals.** Every arrival in a channel
  adds a line to every connection in it, never taken back (`MAX_LINES` 128, less 0 to 23); then
  the server closes it with `renegotiate`. Measured: **after 106 arrivals** the bot's call ended
  so. The core does not rejoin (by design, `docs/ARCHITECTURE.md` → "The Rust core"); the bot has
  to. For music that is a gap of a second. **For a film it ends the share, and with it every
  viewer's watch** ("a watch ends with the share"): everyone has to press Watch again. People hit
  the same, each at their own count; a bot that stays all evening in a busy channel is where it
  shows first.
- **The core ends a call that is offered too fast**: 64 offers at once, then one each 250 ms.
  Seen when the churn joined and left every 250 ms (64 arrivals); not at a pace people keep.
- **A bot receives every voice in the channel**: there is no join that only sends. It costs the
  bot a few tens of kbit/s per speaker, which the core passes on and the bot drops.
- **A bot takes one of the 50 places** of a voice channel (`MAX_VOICE_MEMBERS`).

## 5. Question 4: pause, skip and seek

**Skip and seek change what is sent, not when**: the bot sends the next frame on its schedule and
nothing in the transport sees it (a seek in a film needs a keyframe first: the decoder starts
over, ffmpeg `-ss`, and the first picture after it is an IDR). **A pause is a gap in time**, and
that is where it matters how frames are stamped. Measured in Chromium (`--pause 30:5 --pause
60:0.5`, then a film with `--pause 20:0.5`):

| Pause | Stamped how | Chromium |
|---|---|---|
| 5 s, music | either way | Silence while nothing comes (1 s of concealment a second, all of it silent), then plays on at once. Fine. |
| 0.5 s, music | straight on (`send_voice`) | The jitter buffer's target jumps to **520 ms**; Chromium stretches the music to get there (about 0.5 s of it slowed over 5 s), holds it 8 s late, then speeds it back (6 s). **About 15 s of wrong-sounding music** for half a second of pause. |
| 0.5 s, music | with the gap (`send_voice_at`) | Nothing: the jitter buffer stays at 10 ms. |
| 0.5 s, film | sound straight on (the only way the core has), pictures by the clock | The sound's delay goes to 520 ms and **the picture's is dragged after it to 430 ms**; picture against sound swings from −258 to +102 ms; back to normal after about 22 s. |
| 0.5 s, film | encoded silence sent through the pause, no pictures | Nothing: delays unchanged, one freeze counted (the picture standing still, as it should). |

Why (read in `core/src/voice.rs`): `send_voice` stamps a frame straight after the last one;
`send_voice_at` takes the time it belongs to; `send_screen_video` stamps by the clock, so a pause
shows; **`send_screen_audio` stamps straight after the last one and has no `_at`**. The receiver
then sees sound that arrives later than its stamps say and grows its buffer for it. A long pause
looks like a new start to Chromium and does no harm. The native client ignores timestamps (its
queue plays what comes and refills to 60 ms; the model shows exactly the pause as silence and
nothing after), so the problem is the browser's.

**Rule for both bots**: a pause is either stamped as a gap or filled with silence. For music
that is possible today (`send_voice_at`); for a film today only by sending silence through the
pause (tried, works, costs 1 % of a core and the stream's few kbit/s).

## 6. What is missing, as changes someone can build

**In `core/`**

1. **`Voice::send_screen_audio_at` / `Call::send_screen_audio_at(frame, samples, at)`**, the
   twin of `send_voice_at`: `at` in 48 kHz samples, never back in time. About 30 lines, a test
   in `core/tests/voice.rs` that a frame after a pause carries the gap. With it a film bot pauses
   without sending silence. **S.**
2. (Optional) **`send_screen_video_at(codec, frame, at: Duration)`**: a picture stamped with its
   time in the film instead of the moment it was handed over, so that the bot's timer jitter does
   not become timestamp jitter. Not needed by what was measured (the bot was late by at most
   4 ms). **S.**

Nothing else was missing: joining, sharing with sound, keyframe requests, H.264 only, reading
`limits.screen_mbit` and leaving all worked as they are.

**In `server/`**

3. **Keep the viewers of a share across `renegotiate`**: when a sharer's connection is started
   over and the same member shares again within a few seconds, the watches stay (they are the
   server's to remember, by member, as `watching` is now by session). Or, at the root, **take
   back lines that are stopped** instead of starting over at 128. Either way a test in
   `server/tests/protocol.rs` that a client cannot keep watches it did not ask for, and a line
   under Known gaps until then. **M.** Without it, a film bot in a busy channel loses its
   audience every hundred arrivals.
4. (Optional) **A join that only sends** (`voice_join` with `listen: false`, a feature): the
   server adds no lines for others to that connection. Saves the bot what it drops, and makes it
   immune to (3) as a sharer. **S–M.**

**For operators** (no code): films need `--max-upload-mb`, `--storage-member-mb` and
`--upload-daily-mb` raised, or the bot reads files beside it; a film bot needs a share cap
(`--screen-max-mbit`) above what it sends.

**Left open by this spike** (to be listed under Known gaps when the bots are built): a real
network with loss and NAT, many viewers, Firefox and Safari, the native client itself (only
modelled), runs of hours (the longest was 5 minutes), why Chromium holds the bot's screen sound
longer than a browser's (§3), and the sync's absolute size in a browser.

## 7. What to build on, and how big it is

**Libraries** (all may be used by AGPL-3.0-or-later code):

| | Music bot | Film bot | Licence |
|---|---|---|---|
| Reading files | symphonia 0.5 (pure Rust: MP3, FLAC, Vorbis, AAC, ALAC, WAV in MP4, MKV, Ogg) | `ffmpeg`, run as a process (any file people have) | MPL-2.0; LGPL-2.1+/GPL-2+ as built |
| Resampling | rubato 0.16 (pure Rust) | ffmpeg (`-ar 48000`) | MIT |
| Opus | `opus` 0.4, libopus built from source (as `native/`) | the same | BSD-3-Clause |
| H.264 | | `openh264` 0.9, built from source (as `native/`) | BSD-2-Clause |

The music bot needs no system library at all (a C compiler and cmake to build libopus) and no
program beside it. The film bot needs `ffmpeg` installed where it runs: a dependency of the bot,
not of the server. Linking libav* instead (`ffmpeg-next`) was not tried; it would bring the same
code as a system library and more to build. Not tried either: transcoding a film ahead of time
with libx264 (GPL-2+) to constrained baseline with a keyframe every 2 s and sending it without
encoding at play time, which would save the encoder's share of the CPU at the price of a viewer
waiting up to 2 s for a picture.

**Patents**: H.264 is covered by patents, and Cisco pays the royalties only for its own OpenH264
binary, downloaded at run time; OpenH264 compiled from source (as here, and as `native/` does)
carries no licence to them. `native/` already lives with this; a film bot adds an encoder that
runs all day on a server. Whoever ships it should decide whether to load Cisco's binary instead
(the `openh264` crate can) — not a question this spike can settle. VP8 would avoid it but would
not reach the native client.

**Size**, in the proposal's measures (S a few days, L several weeks):

| Piece | What | Size |
|---|---|---|
| a | `send_screen_audio_at` in the core (§6.1) | S |
| b | Viewers kept across `renegotiate`, or lines taken back (§6.3) | M |
| c | **A media runtime for bots**, shared by both: a call that rejoins (after `renegotiate`, a lost connection) and starts its share again; a pacing loop on an absolute clock; a decoder in a process or thread that runs ahead into a bounded queue; pause as a gap or silence, skip, seek with a keyframe; staying under `limits.screen_mbit`; fetching a server's file through the core's HTTP and checking its signed hash. The spike is a sketch of most of it. | M |
| d | **Music** on (c): symphonia, a queue, its kept panel and presses (steps 2, 3, 6) | S–M |
| e | **Film** on (c) and (a): ffmpeg, OpenH264, its panel; operators told about file sizes | M |

So steps 7 and 8 are **five pieces, two of them small and outside the bots**, about one L
together rather than two: the cost is in (c), done once. Music can ship before (a) and (b); film
should not ship before (a), and not to busy channels before (b).

## 8. Risks

- **CPU on the operator's machine.** A film is a third of a core at 720p and three quarters at
  1080p on this one; a small VPS with one core plays one film at 720p. Music is free.
- **A film is far larger than the server's limits** (§4); "a file of this server" needs an
  operator's decision for every film bot.
- **The audience lost every hundred arrivals** until (b) is built.
- **Sync in browsers is not settled**: the bot is about 30 ms behind a browser's share in the
  same measurement, and the measurement's own bias is unknown. Nobody will notice 30 ms; nobody
  has checked the absolute number.
- **No feedback on viewers' bandwidth**: one stream for all, at what the bot chooses. A weak
  viewer gets a broken picture and asks for keyframes; the server rations them.
- **H.264 patents** (§7) for whoever distributes the film bot.
- **Everything was on loopback.** A real network adds loss (Opus FEC is on; video is resent on
  NACK) and jitter the bot does not see.
