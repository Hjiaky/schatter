# Schatter, native

Schatter as a desktop program written in Rust: text, voice and screen
sharing, without a browser inside. It looks and works like the web client
(the same themes, layout, words in English and German, and features) and
talks to the same servers. Version **0.1.0**. What it does and does not do yet is in
[RELEASE.md](RELEASE.md); where it looks other than the web client, and why, in
[LOOK.md](LOOK.md) (`./compare.sh` photographs both side by side).

![The native client watching a screen shared from a browser](screenshot.png)

It is a window (drawn with [Rune](https://github.com/anomalyco/rune)) on
[`schatter-core`](../core), which does the talking to the server, and five
small crates of its own. The words come
from the web client (`client/src/locales`, read at build time, with
`locales/` for what only this program says), and so do the icons and the
emoji list.

| | |
|---|---|
| `src/` | the program: `ui.rs` and `ui/` the window (one file per part of the web client: rail, sidebar, chat, members, screens, dialogs, settings, soundboard, emoji), `net.rs` the thread with the connections, the call and the media (a share's pictures and sound come from `crates/share` and are sent from here), `fetch.rs` pictures, files and uploads, `sounds.rs` the soundboard's sounds, `store.rs` what is kept between runs, `stage.rs` the pictures of watched screens, `desktop.rs` notifications, tray and keys outside the window, `play.rs` a game's panel and invitations (`ui/game.rs` where they are shown), `effects.rs` what the Liquid metal and Clear glass themes draw beyond Rune (`ui/material.rs` marks where), `offer.rs` a newer version a server offers (shown as a link, never downloaded here), `icon.rs` the program's icon and its desktop entry, `main.rs` the arguments and the window |
| `crates/audio` | Opus, a mixer with a queue per voice and sound of its own (one after another, or a game's, over each other), echo cancellation (WebRTC's AEC3), the sound card (or none) and the choice of device |
| `crates/video` | H.264 in and out (OpenH264; out on several threads, at a bit rate that can change while it runs; out of the graphics card on Windows where it has an encoder, `encoder_mf.rs`, that has proved itself and whose every frame is checked, `card.rs` and `held.rs`), a decoder guarded against hostile streams, the colour conversions both need (`convert.rs`), screen capture: X11 (screen, monitor, window, pointer; through shared memory), Wayland (the desktop's portal and PipeWire), Windows (Desktop Duplication, `capture_dxgi.rs`, or GDI where that is not to be had); `--example measure` times each step |
| `crates/share` | a screen shared, for any program: it knows nothing of Schatter. Asked for a share (what, with the pointer or not, how often, how large, at what bit rate, sharp or moving, with sound or not), it looks at the screen at an even pace on a thread of its own and hands back H.264 pictures (and says which are whole ones), the screen's sound in frames of 20 ms (Linux: a PipeWire sink of its own, `sound_linux.rs`; Windows: WASAPI's loopback, `sound_windows.rs`), a small picture of what is shared, and the one failure that ends it; a whole picture can be asked for, the bit rate changed, the share stopped. It queues nothing: `Share::start` calls the caller, `Share::queued` fills queues with an end and drops what finds them full. Capture, encoding and the list of what can be shared (`targets`) stay in `crates/video`, which it builds on and hands `targets` on from |
| `crates/gate` | what of the microphone is sent: a high-pass, noise suppression (RNNoise, compiled in), a voice gate and a level control; and the made-up sounds it is measured with |
| `crates/game` | the game host: a game module (WebAssembly) in wasmi on a thread of its own, with fuel, a memory limit and the ends of `docs/design/games-proposal.md` §5.4; signing what a game sends and checking what arrives; the few sounds a game may ask for, made here (`cargo run -p schatter-game --example hear -- pool.wav` writes what a break sounds like); pool and Schrottdrift, built from `../games/pool` and `../games/schrottdrift`, included as `modules/*.wasm`. Over the server it is wired to a table (`src/net.rs`), at one window to a loopback |

## Build and run

```bash
# Debian/Ubuntu
sudo apt install build-essential cmake pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
    libwayland-dev libvulkan-dev libfontconfig-dev libxcb1-dev libasound2-dev \
    libpipewire-0.3-dev clang

cd native
cargo run --release                                   # asks which server, or goes where it went last
cargo run --release -- --address https://chat.example.org --invite CODE --name Mo
cargo run --release -- --address http://127.0.0.1:4747 --claim TOKEN    # a server's first start
```

Running needs a Vulkan driver (on Windows, DirectX). What is kept is in
`~/.config/schatter-native/` (`$XDG_CONFIG_HOME/schatter-native`;
`%APPDATA%\Schatter\native` on Windows; `$SCHATTER_NATIVE_DIR` to put it
elsewhere):

| | |
|---|---|
| `identity.json` | the key; the file the web client exports and imports, so the same person can be used from both (Settings → Profile exports and imports it too) |
| `server.json` | the servers in the rail, in their order, each with the key it had on the first visit |
| `settings.json` | the settings: theme, accent, language, sounds, notifications, devices, keys, screen sharing, volumes |
| `voice.json` | the voice gate: when the microphone is sent (`voice`, only while a voice is heard, the default; or `always`), its sensitivity (0 to 10, default 6), whether noise is taken out (`clean`), whether a quiet voice is raised (`level`), how long it stays open after the voice (`hold`, in ms: 100 to 1500 in steps of 50, default 300) |
| `sounds.json`, `sounds/` | one's own sounds of the soundboard |
| `avatar` | one's picture, as it is sent to servers |

On Windows the screen's sound is what the output device plays (WASAPI's
loopback). On Linux, sharing the screen's sound needs PipeWire with `pactl`,
`pw-link`, `pw-dump` and `parec` (`pipewire-pulse`, `pulseaudio-utils`);
without them the screen is shared without sound. What is shown (the whole
screen, a monitor, a window), the pointer and the sound are chosen with a
right click on the Share button of the voice panel. Under Wayland the screen
is chosen in the desktop's own dialog (the portal).

Packages: `native.yml` makes an AppImage
(`packaging/appimage.sh`) and a Windows installer for the current user
(`packaging/windows/schatter.nsi`, NSIS). The AppImage holds the program
only; the libraries above are the desktop's.

| Key | |
|---|---|
| Enter | send what is written |
| Shift+Enter | a new line |
| Up (in an empty line) | edit one's last message |
| Escape | close what is open; stop replying or editing |
| Ctrl+J | join the voice channel, or leave it |
| Ctrl+Shift+J | go to the next voice channel |
| Tab | next field of the form |
| Ctrl+M / Ctrl+D | mute / deafen |
| Ctrl+G | send the microphone always, or only when I speak |
| Ctrl+E | write an ephemeral message (to whoever is here now, kept by nobody), or stop |
| Ctrl+Shift+S | share the screen, or stop |
| Ctrl+Shift+W | watch the screen someone shares, or stop |
| Ctrl+Tab | next text channel |
| Ctrl+Shift+P | the game picked in the Games button's list (pool, at first) for its players at this window, or close the game there is (in pool: the pointer aims, press and pull back to shoot, Escape lets go without shooting; ← → aim, ↑ ↓ or the wheel power, W S or the dot on the cue ball in the panel where the cue strikes it, space shoots; in Schrottdrift: A D walk, W jumps, drag aims, space fires, and the rest is said under the panel) |
| Ctrl+Shift+O | invite this channel to the game picked, over the server, or close the game (and get up from its table) (or the Games button) |
| Ctrl+Shift+G | join the newest game someone invited to in this channel (or the Games button, or the button under the invitation) |
| Ctrl+Shift+K | a game's sounds on or off (or the Games button, or the button above the game) |
| Ctrl+PageDown | next server |
| Ctrl+, | settings |
| Ctrl+Q | quit |

Push to talk takes a key of one's choice, and mute and deafen can have keys
that work while another program is in front (Settings → Voice). Everything
is also a button.

**Games** are behind the Games button in the channel's header, here as in
the web client: a row for each game (pool for two, and Schrottdrift, a
turn-based artillery duel for two to eight: `../games/schrottdrift`), and
under the one picked how many play, its players at this window, inviting
the channel; joining the newest invitation, the game's sounds, closing
it; the keys above are shortcuts to the same. **A game with someone else**
needs a server that has
tables on: an owner or admin switches them on, from the Games button or
in the server's settings ("Tables for games"), and the operator can keep
them off with `--no-tables`. Where they are off, the Games button says so,
and so does every invitation.
An invitation is an ordinary message; clients without games show its text.
The one who invites has the first seat and whoever joins next the others,
as many as the invitation says play; then the game starts. Who sits down
after them and before the first move watches, and one who comes later
cannot catch up yet (the game stops at the first message it missed).

## This is its own workspace, with a lockfile that matters

`native/` is not part of the workspace at the repository's root: it needs
system libraries the server does not, and it holds Rune to one commit.

Rune is not released. `Cargo.toml` takes it at one commit of its `dev`
branch, and with it the eight crates Rune has changed (`[patch.crates-io]`:
Cargo does not take a dependency's patches, so they are named here, all at
the same commit). To move to another commit, change every `rev` at once
and compare the list with `[patch.crates-io]` in Rune's own `Cargo.toml`
at that commit. `rune-fx`, Rune's effects (the Liquid metal and Clear glass
themes, `src/effects.rs`), comes from the same repository and moves with it.

Rune asks for less than it needs of a few crates it shares with this
program (it is built with its own lockfile), so `Cargo.lock` here decides
whether it builds. Where it did not, the version Rune needs is named in
`Cargo.toml` (`image`, `zbus`, and `wayland-client`, which this program
does not use itself), and Cargo moved the lock there. **Do not run
`cargo update` here**: it moves everything at once, and what then breaks
is hard to tell apart. Security fixes are taken one crate at a time,
`cargo update -p <crate> --precise <version>` with the version the root
`Cargo.lock` has where it has one, checking that nothing moved but that
crate and what it strictly needs, and then running the checks below
(as for `rustls`, `bytes`, `url`, `curve25519-dalek`, `tokio` and a few
more in December 2026). The server is a test dependency here, built
with this lock's versions; the `native-lock` job of
`.github/workflows/ci.yml` runs the server's own tests under them and
fails if that would move any crate this lock holds.

The workspace declares `rust-version` 1.95, which Rune's code needs (it
uses `if let` guards); `native.yml` checks that it builds with that
toolchain, and
moving Rune to another commit may raise it.

## Checks

```bash
cd native
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace          # crates and store; no display needed
./e2e.sh [dir for screenshots]  # the whole program, see below
./interop.sh                    # with the web client in a browser, see below
./share-sound.sh                # a screen's sound and echo in a room, in a real PipeWire
./wayland.sh                    # sharing through the portal, and the window, under Wayland
./windows.sh                    # the Windows build under Wine
./screens.sh                    # several monitors and twice the scale, on Xorg's dummy driver
./verify_memory.sh              # the picture cache's memory, measured in the window
xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p schatter-video --test share_target
xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p schatter-share --test share
```

`share` (`crates/share/tests/share.rs`) is a share from end to end without
a server and without the program: it paints a window in known colours,
shares the screen, decodes the pictures and looks for the colours where
they were painted; then it asks for a whole picture, counts the pictures
of a screen that does not change (one a second), shares a target that is
not there (which fails), stops, and takes nothing for a while (pictures
are dropped, nothing grows). On Windows it runs on the desktop
(`native.yml`, and under Wine in `windows.sh`). Without a display, or
under Wayland, it says "not run" and passes, unless
`SCHATTER_SHARE_MUST_RUN` is set; on a desktop it covers the screen for
some twenty seconds.

`share_target` checks that a window or monitor that is not there is never
shared as the whole screen; without a display it says "not run" and
passes. `verify_memory.sh` fills a server with thumbnails and measures
the program on Xvfb (it needs `xvfb openbox mesa-vulkan-drivers`).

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
same person. On the way it tests the microphone in the settings, mutes and
turns down the sound of a watched screen, and checks the words a closed
call is explained in. Then `look` (`tests/look.rs`) fills two servers and
goes through the window: formatted messages, a reply, a mention, editing,
a reaction, several lines, the settings, a member's card, adding a server
by its claim, its menu, the file browser (a folder made, a file moved into
it) and the soundboard (a sound renamed, given a colour and a role, taken
away). A click on a notification is tested against a stand-in notification
daemon on a bus of its own. It needs `xvfb openbox xdotool imagemagick
mesa-vulkan-drivers dbus`.

`interop.sh` does the same with the web client in a headless Chromium as
the other participant (24 checks): text both ways, the browser's voice
heard here and this client's tone measured in the browser at 1000 Hz, mute
shown and silent there, the browser's screen watched here in the colours
it was sent in (it starts in VP8 and is told by the server to change to
H.264, which this client can show), its sound played, this client's screen
playing in the browser, and a game of pool over the server, which the
browser starts and both play shot by shot with the same hash until the
browser switches tables off. It also needs Playwright with Chromium and `pnpm`.

The pool module is built from `../games/pool` (its own cargo project, for
`wasm32-unknown-unknown`) by `../games/pool/build.sh`, which copies it to
`crates/game/modules/pool.wasm` with its SHA-256; the built file is
committed, so `native/` builds without the wasm target. `build.sh --check`
builds it twice from nothing and compares both with the committed file;
`cargo test -p schatter-game` checks that the committed file is the one its
hash names, runs pool in two instances and on two threads against each
other, and runs hostile modules and messages against the host.

Environment variables for tests: `SCHATTER_AUDIO=tone:<hz>` or `null`
replaces the sound card; `SCHATTER_ENCODER=software` keeps a shared screen off the graphics
card's encoder (Windows); `SCHATTER_GATE=off` sends the microphone as it is
captured (always, not cleaned: a steady tone is no voice, and the gate would
send none of it, so `e2e.sh` and `interop.sh` set this), `always` sends it
always and cleaned, `voice` only while a voice is heard; this changes the run,
not what is kept. `--trace` prints one line per event.

`cargo test --release -p schatter-gate -- --nocapture` prints what the gate
lets through of speech and of each noise, against a gate that goes by
loudness alone; `docs/testing.md` keeps what it printed.
