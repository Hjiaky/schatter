# Schatter, native

Schatter as a desktop program written in Rust: text, voice and screen
sharing, without a browser inside. Version **0.1.0-rc.1**: a release
candidate, to be tried by people on real desktops before it is called 0.1.
What it does and does not do yet is in [RELEASE.md](RELEASE.md).

![The native client watching a screen shared from a browser](screenshot.png)

It is a window (GPUI) on [`schatter-core`](../core), which does the
talking to the server, and five small crates of its own:

| | |
|---|---|
| `src/` | the program: `ui.rs` the window, `net.rs` the thread with the connection, the call and the media, `store.rs` what is kept between runs, `stage.rs` the pictures of watched screens |
| `crates/audio` | Opus, a mixer with a queue per voice and short clips played once, the sound card (or none, or playback alone) |
| `crates/video` | H.264 in and out (OpenH264), a decoder guarded against hostile streams, screen capture (X11) |
| `crates/input` | a text field for GPUI, after GPUI's own example |
| `crates/gate` | what of the microphone is sent: a high-pass, noise suppression (RNNoise, compiled in), a voice gate and a level control; and the made-up sounds it is measured with |
| `crates/game` | the game host: a game module (WebAssembly) in wasmi on a thread of its own, with fuel, a memory limit and the ends of `docs/design/games-proposal.md` §5.4; signing what a game sends and checking what arrives; the few sounds a game may ask for, made here (`cargo run -p schatter-game --example hear -- pool.wav` writes what a break sounds like); pool, built from `../games/pool`, included as `modules/pool.wasm`. Over the server it is wired to a table (`src/net.rs`), at one window to a loopback |

## Build and run

```bash
# Debian/Ubuntu
sudo apt install build-essential cmake pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
    libwayland-dev libvulkan-dev libfontconfig-dev libxcb1-dev libasound2-dev

cd native
cargo run --release                                   # asks which server, or goes where it went last
cargo run --release -- --address https://chat.example.org --invite CODE --name Mo
cargo run --release -- --address http://127.0.0.1:4747 --claim TOKEN    # a server's first start
```

Running needs a Vulkan driver. Identity and the server's key are kept in
`~/.config/schatter-native/` (`$SCHATTER_NATIVE_DIR` to put them elsewhere);
`identity.json` is the file the web client exports and imports, so the same
person can be used from both. `voice.json` keeps the voice gate as it was
left: when the microphone is sent (`voice`, only while a voice is heard, the
default; or `always`), its sensitivity (0 to 10, default 6) and whether noise
is taken out (`clean`). The voice bar has buttons for all three.

| Key | |
|---|---|
| Enter | send what is written |
| Ctrl+J | join the voice channel, or leave it |
| Ctrl+Shift+J | go to the next voice channel |
| Tab | next field of the form |
| Ctrl+M / Ctrl+D | mute / deafen |
| Ctrl+G | send the microphone always, or only when I speak |
| Ctrl+Shift+S | share the screen, or stop |
| Ctrl+Shift+W | watch the screen someone shares, or stop |
| Ctrl+Tab | next text channel |
| Ctrl+Shift+P | a game of pool for two at this window, or close it (in the game: the pointer aims, press and pull back to shoot, Escape lets go without shooting; ← → aim, ↑ ↓ or the wheel power, space shoots) |
| Ctrl+Shift+O | invite this channel to a game of pool over the server, or close the game (and get up from its table) |
| Ctrl+Shift+G | join the newest game someone invited to in this channel (or the button under the invitation) |
| Ctrl+Shift+K | a game's sounds on or off (or the button above the game) |
| Ctrl+Q | quit |

Everything is also a button.

**Pool with someone else** needs a server that has tables on: an owner or
admin switches them on (a signed action; the web client and this program
do not have a button for it yet, the core's `Action::Tables` does), and the
operator can keep them off with `--no-tables`. Where they are off, the
program says so in place of the invite button and under every invitation.
An invitation is an ordinary message; clients without games show its text.
The one who invites breaks and whoever joins first plays; a third who sits
down before the first shot watches, and one who comes later cannot catch
up yet (the game stops at the first message it missed).

## This is its own workspace, with a lockfile that matters

`native/` is not part of the workspace at the repository's root. GPUI
0.2.2 does not build against the newest version of everything: one of its
dependencies (`xattr` 0.2.3) needs a `libc` that still has `ENOATTR` on
Linux, and the server (a test dependency here) needs `libc` 0.2.180 or
newer. `Cargo.lock` holds the versions GPUI was released with and `libc`
0.2.183, which satisfies both. **Do not run `cargo update` here**; add a
dependency and check that `libc` stayed where it was.

## Checks

```bash
cd native
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace          # crates and store; no display needed
./e2e.sh [dir for screenshots]  # the whole program, see below
./interop.sh                    # with the web client in a browser, see below
```

`e2e.sh` starts a real server, the real binary on a virtual display, and a
second participant made of the core, and presses keys: messages both ways
(signed), a game of pool at the window (two shots, both games saying the
same hash after each), pool over the server against the second
participant, who runs the same game host and module (an invitation the
program joins from the channel, shots from both with the same hash on both
sides after every one, the owner switching tables off mid-game, which the
program says and survives, and an invitation from the program that the
other reads and joins), voice both ways (the program's microphone is replaced by a tone
of 1000 Hz, which has to arrive; the other's voice has to be heard and
played), muting, watching a screen that turns from red to blue, sharing
its own screen (which the other decodes and finds the program's window
in), the server going away and coming back (it reconnects and is in voice
again by itself), and a second start that goes to the same server as the
same person. It needs `xvfb openbox xdotool imagemagick
mesa-vulkan-drivers`.

`interop.sh` does the same with the web client in a headless Chromium as
the other participant (20 checks): text both ways, the browser's voice
heard here and this client's tone measured in the browser at 1000 Hz, mute
shown and silent there, the browser's screen watched here in the colours
it was sent in (it starts in VP8 and is told by the server to change to
H.264, which this client can show), its sound played, this client's screen
playing in the browser. It also needs Playwright with Chromium and `pnpm`.

The pool module is built from `../games/pool` (its own cargo project, for
`wasm32-unknown-unknown`) by `../games/pool/build.sh`, which copies it to
`crates/game/modules/pool.wasm` with its SHA-256; the built file is
committed, so `native/` builds without the wasm target. `build.sh --check`
builds it twice from nothing and compares both with the committed file;
`cargo test -p schatter-game` checks that the committed file is the one its
hash names, runs pool in two instances and on two threads against each
other, and runs hostile modules and messages against the host.

Environment variables for tests: `SCHATTER_AUDIO=tone:<hz>` or `null`
replaces the sound card; `SCHATTER_GATE=off` sends the microphone as it is
captured (always, not cleaned: a steady tone is no voice, and the gate would
send none of it, so `e2e.sh` and `interop.sh` set this), `always` sends it
always and cleaned, `voice` only while a voice is heard; this changes the run,
not what is kept. `--trace` prints one line per event.

`cargo test --release -p schatter-gate -- --nocapture` prints what the gate
lets through of speech and of each noise, against a gate that goes by
loudness alone; `docs/testing.md` keeps what it printed.
