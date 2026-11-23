# Schatter, native

Schatter as a desktop program written in Rust: text, voice and screen
sharing, without a browser inside. Version **0.1.0-rc.1**: a release
candidate, to be tried by people on real desktops before it is called 0.1.
What it does and does not do yet is in [RELEASE.md](RELEASE.md).

![The native client watching a screen shared from a browser](screenshot.png)

It is a window (GPUI) on [`schatter-core`](../core), which does the
talking to the server, and three small crates of its own:

| | |
|---|---|
| `src/` | the program: `ui.rs` the window, `net.rs` the thread with the connection, the call and the media, `store.rs` what is kept between runs, `stage.rs` the pictures of watched screens |
| `crates/audio` | Opus, a mixer with a queue per voice, the sound card (or none) |
| `crates/video` | H.264 in and out (OpenH264), a decoder guarded against hostile streams, screen capture (X11) |
| `crates/input` | a text field for GPUI, after GPUI's own example |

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
person can be used from both.

| Key | |
|---|---|
| Enter | send what is written |
| Ctrl+J | join the voice channel, or leave it |
| Ctrl+Shift+J | go to the next voice channel |
| Tab | next field of the form |
| Ctrl+M / Ctrl+D | mute / deafen |
| Ctrl+Shift+S | share the screen, or stop |
| Ctrl+Shift+W | watch the screen someone shares, or stop |
| Ctrl+Tab | next text channel |
| Ctrl+Q | quit |

Everything is also a button.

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
(signed), voice both ways (the program's microphone is replaced by a tone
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

Two environment variables exist for tests: `SCHATTER_AUDIO=tone:<hz>` or
`null` replaces the sound card, and `--trace` prints one line per event.
