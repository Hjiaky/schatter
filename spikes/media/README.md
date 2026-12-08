# Media spike

Can a program built on `schatter-core` be heard and seen in a voice channel
through the server as it is? A throwaway that answers it by trying, for steps 7
(music) and 8 (film) of `docs/design/bots-proposal.md`. It is not part of the
workspace, nothing depends on it, and it changes nothing under `core/`,
`server/`, `client/` or `native/`. What came out is in
[`docs/design/bots-media-spike.md`](../../docs/design/bots-media-spike.md).

## What it is

`media-spike` (Rust, on `../../core`) starts the real server binary on a port
of its own (as `e2e/common.mjs` does), claims it, lets in a bot (the owner
marks it as one) and a listener, and then:

| | |
|---|---|
| `music FILE` | The bot reads the file with symphonia, resamples to 48 kHz with rubato, encodes stereo Opus (libopus, 128 kbit/s, 20 ms) on a thread of its own and sends one frame every 20 ms on an absolute schedule with `Call::send_voice` (or `send_voice_at`, `--stamp-gaps`). A second program on the core joins the same channel and takes the bot's voice. `--pause AT:FOR` stops sending for a while. |
| `film FILE` | The bot starts a screen share with sound. Two `ffmpeg` processes decode the file (picture scaled to `--width`×`--height` at `--fps`, sound as 48 kHz stereo); OpenH264 (constrained baseline, as the core sends) and libopus encode on threads of their own; pictures and sound go out on one clock with `send_screen_video` / `send_screen_audio`, and a keyframe the server asks for is made at the next picture. The watcher (core, H.264 only, as the native client) watches the share and decodes both. |
| `churn` | The bot sits in the channel while others join and leave, to see what that does to its connection. |
| `serve` | A server with an owner and an invite, for `control.mjs`. |

What is measured, on one clock (one process): when each frame was handed to
the core by the bot and when it came out of the listener's core; loss,
order, whether the bytes are the same, latency through the server, jitter,
drift; CPU time of the encoder threads (`CLOCK_THREAD_CPUTIME_ID`), of the
ffmpeg processes and of the server (`/proc`). `native_model` replays the
arrival times through the native client's decode budget and jitter queue
(`native/src/net.rs`, `native/crates/audio/src/mixer.rs`) — a model of it,
not the client. For films, the test film has a white picture and a 2 kHz
beep at the same moment every 2 s: the watcher notes when each is decoded,
which says whether picture and sound stay together through the server.

`browser.mjs` (Playwright) runs the same with the real web client in
Chromium listening and watching, and reads Chromium's own statistics of the
bot's tracks every second (`getStats`): loss, jitter buffer delay and
target, concealment, time stretching, pictures decoded and dropped, freezes,
the codec as negotiated. For films it also catches the marks where Chromium
shows the picture (`requestVideoFrameCallback`) and plays the sound (in the
audio graph). That method has a bias of its own, so `control.mjs` measures
the same marks shared by one browser to another through the web client's
own screen share.

## Run

```bash
# once: the server and the web client (at the repository root)
pnpm --dir client install && pnpm --dir client build
cargo build --release -p schatter-server

# here
./make-media.sh                 # test files into media/ (needs ffmpeg with libx264, libmp3lame, libvorbis)
cargo build --release

./target/release/media-spike music media/music.flac --seconds 300
./target/release/media-spike music media/music.ogg --seconds 60 --pause 20:5 --pause 40:0.5 [--stamp-gaps]
./target/release/media-spike film media/film.mp4 --seconds 60 [--kbit 2500] [--width 1280 --height 720 --fps 30] [--gop 60] [--pause 20:5]
./target/release/media-spike churn --joins 140
./target/release/media-spike film media/film.mp4 -- --screen-max-mbit 2    # server arguments after --

node browser.mjs music media/music.ogg --seconds 90 --pause 30:5
node browser.mjs film media/film.mp4 --seconds 60
node control.mjs 60

python3 summary.py out/*.txt    # the reports, readable
```

Each run prints `REPORT {json}`. `SCHATTER_BIN` picks another server binary;
`SPIKE_SERVER_LOG=1` shows what the server says.

## Building needs

A C compiler and `cmake` (libopus and OpenH264 are compiled from their
source by their crates: no system library), and `ffmpeg` on the `PATH` for
`film`. The libraries and their licences:

| | Licence | Pure Rust |
|---|---|---|
| symphonia 0.5 (MP3, FLAC, Vorbis, AAC, ALAC, WAV; MP4, MKV, Ogg) | MPL-2.0 | yes |
| rubato 0.16 | MIT | yes |
| opus 0.4 → libopus 1.x (built from source) | MIT/Apache-2.0 → BSD-3-Clause | no (C) |
| openh264 0.9 → OpenH264 (built from source) | BSD-2-Clause | no (C++) |
| ffmpeg (the program, run as a process) | LGPL-2.1+ / GPL-2+ as built | no |

All of them may be used by an AGPL-3.0-or-later program. H.264 has patents
that the source licence of OpenH264 does not cover (see the design note).

## Results kept

`results/` holds the reports of the runs the design note quotes (`python3
summary.py results/*.txt` reads them; the `BROWSER-REPORT` and
`CONTROL-REPORT` lines are Chromium's). `screenshot.png` is the web client
watching the bot's film.
