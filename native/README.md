# Schatter, native

Schatter as a desktop program written in Rust: text, voice and screen
sharing, without a browser inside. It looks and works like the web client
(the same themes, layout, words in English and German, and features) and
talks to the same servers. Version **0.1.0-rc.2**: a release candidate, to
be tried by people on real desktops before it is called 0.1. What it does
and does not do yet is in [RELEASE.md](RELEASE.md).

![The native client watching a screen shared from a browser](screenshot.png)

It is a window (GPUI) on [`schatter-core`](../core), which does the
talking to the server, and four small crates of its own. The words come
from the web client (`client/src/locales`, read at build time, with
`locales/` for what only this program says), and so do the icons and the
emoji list.

| | |
|---|---|
| `src/` | the program: `ui.rs` and `ui/` the window (one file per part of the web client: rail, sidebar, chat, members, screens, dialogs, settings, soundboard, emoji), `net.rs` the thread with the connections, the call and the media, `fetch.rs` pictures, files and uploads, `sounds.rs` the soundboard's sounds, `store.rs` what is kept between runs, `stage.rs` the pictures of watched screens, `desktop.rs` notifications, tray and keys outside the window, `share_sound.rs` the sound of a shared screen (Linux) |
| `crates/audio` | Opus, a mixer with a queue per voice and sound of its own, echo cancellation (WebRTC's AEC3), the sound card (or none) and the choice of device |
| `crates/video` | H.264 in and out (OpenH264), a decoder guarded against hostile streams, screen capture: X11 (screen, monitor, window, pointer), Wayland (the desktop's portal and PipeWire), Windows (GDI) |
| `crates/input` | a text field for GPUI, after GPUI's own example; one line or several |
| `crates/gate` | what of the microphone is sent: a high-pass, noise suppression (RNNoise, compiled in), a voice gate and a level control; and the made-up sounds it is measured with |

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
| `voice.json` | the voice gate: when the microphone is sent (`voice`, only while a voice is heard, the default; or `always`), its sensitivity (0 to 10, default 6), whether noise is taken out (`clean`), whether a quiet voice is raised (`level`) |
| `sounds.json`, `sounds/` | one's own sounds of the soundboard |
| `avatar` | one's picture, as it is sent to servers |

On Windows the screen's sound is what the output device plays (WASAPI's
loopback). On Linux, sharing the screen's sound needs PipeWire with `pactl`,
`pw-link`, `pw-dump` and `parec` (`pipewire-pulse`, `pulseaudio-utils`);
without them the screen is shared without sound. Under Wayland the screen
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
| Ctrl+PageDown | next server |
| Ctrl+, | settings |
| Ctrl+Q | quit |

Push to talk takes a key of one's choice, and mute and deafen can have keys
that work while another program is in front (Settings → Voice). Everything
is also a button.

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
./share-sound.sh                # a screen's sound and echo in a room, in a real PipeWire
./wayland.sh                    # sharing through the portal, and the window, under Wayland
./windows.sh                    # the Windows build under Wine
./screens.sh                    # several monitors and twice the scale, on Xorg's dummy driver
```

`e2e.sh` starts a real server, the real binary on a virtual display, and a
second participant made of the core, and presses keys: messages both ways
(signed), voice both ways (the program's microphone is replaced by a tone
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
the other participant (20 checks): text both ways, the browser's voice
heard here and this client's tone measured in the browser at 1000 Hz, mute
shown and silent there, the browser's screen watched here in the colours
it was sent in (it starts in VP8 and is told by the server to change to
H.264, which this client can show), its sound played, this client's screen
playing in the browser. It also needs Playwright with Chromium and `pnpm`.

Environment variables for tests: `SCHATTER_AUDIO=tone:<hz>` or `null`
replaces the sound card; `SCHATTER_GATE=off` sends the microphone as it is
captured (always, not cleaned: a steady tone is no voice, and the gate would
send none of it, so `e2e.sh` and `interop.sh` set this), `always` sends it
always and cleaned, `voice` only while a voice is heard; this changes the run,
not what is kept. `--trace` prints one line per event.

`cargo test --release -p schatter-gate -- --nocapture` prints what the gate
lets through of speech and of each noise, against a gate that goes by
loudness alone; `docs/testing.md` keeps what it printed.
