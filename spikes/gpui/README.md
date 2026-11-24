# GPUI spike

Can [GPUI](https://gpui.rs) (0.2.2, from crates.io) carry the interface of a
Schatter client written in Rust? A throwaway that answers three questions
in one window. It is not part of the workspace and nothing depends on it.

![The spike under a virtual display](screenshot.png)

```bash
cargo run --release             # stays open: scroll, V for the video, M to mute
cargo run --release -- --auto   # runs through the phases, prints a table, quits
PYTHON=python3 ./run-headless.sh /tmp/shots   # without a screen or a desktop
```

Building needs `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
libvulkan-dev libfontconfig-dev libxcb1-dev` and a C compiler; running needs
a Vulkan driver.

## What was asked, and what came out

**1. A channel of 10 000 messages with mixed formatting.** Works. `list`
with a `ListState` anchored at the bottom is the element a chat needs:
rows of any height, measured as they come into view, so opening the
channel or jumping into the middle of it lays out a screenful and not ten
thousand. One `StyledText` per message with highlights over it gives bold,
italic, colour, background (code, mentions, spoilers) and underline
(links), wraps, and falls back to other fonts for emoji, Cyrillic and CJK
without being told to.

**2. A 1080p picture replaced 60 times a second.** Works, by hand: every
frame becomes a `RenderImage` (BGRA, a buffer of its own) shown with
`img`, and the one it replaces has to be taken out of the atlas with
`Window::drop_image`, or it stays for good. With that, memory is flat
(about 65 MB for the share, the same after six seconds as after twelve).
There is no path for the YUV a decoder puts out and none that avoids the
copy, on Linux or Windows; macOS has one (`paint_surface`).

**3. A tray icon and a key that works in other programs.** Not in GPUI;
two crates beside it (`src/desk.rs`, 130 lines), on threads of their own,
that only tell the window "toggle":

- Tray: `ksni`, a StatusNotifierItem on D-Bus (KDE; GNOME with an
  extension). Checked against a stand-in for the panel
  (`headless/tray_host.py`): the icon registers, turns red and says
  "muted" when the key is pressed, and a click on it unmutes. Windows needs
  another crate behind the same few lines.
- Global key: `global-hotkey`, which grabs the key from the X server.
  Checked with another program holding the focus. Under Wayland there is
  nothing to grab: the compositor hands out global keys through the
  GlobalShortcuts portal, as the Electron shell found
  (`docs/design/desktop.md` §5). This spike does not speak it.

## What it did not answer

**How fast it is.** This was run where there is no graphics card: Vulkan
on the CPU (llvmpipe), 1500 × 900. Everything came out at 17 to 20 frames a
second, the window standing still included, so the number is the software
renderer's and says nothing about GPUI. Scrolling and the video each cost a
few milliseconds of the main thread per frame on top of that. The table
that matters is the one `--auto` prints on a machine with a graphics card;
it has not been run on one.

```
phase                       fps   median     95th    worst cpu median  skipped   memory
messages, still            19.0  48.0 ms  64.1 ms  80.1 ms    33.5 ms            170 MB
messages, scrolling        18.0  48.1 ms  64.1 ms  96.0 ms    37.5 ms            175 MB
video                      17.0  63.9 ms  79.9 ms  80.1 ms    35.4 ms  249/351   241 MB
video and scrolling        18.5  48.0 ms  79.9 ms  80.1 ms    34.4 ms  241/353   241 MB
```

Also not looked at: Windows, a real Wayland session, text input and input
methods, selecting text across messages, links one can click, screen
readers, and the design tokens of `docs/design/identity.md`.

## What it cost to get here

- **It does not build from crates.io as it is.** A fresh resolution picks
  a `libc` in which an old dependency of GPUI (`xattr` 0.2.3, through its
  HTTP client) no longer compiles. `Cargo.lock` here started as the one
  GPUI was published with, which pins `libc` 0.2.177. Keep it.
- **688 crates**, a first build of about two minutes, a release binary of
  30 MB before anything of Schatter's is in it.
- **It panics where it could refuse.** On a Wayland compositor without a
  seat (no keyboard or mouse) it stops in an `unwrap`. Under X11 without a
  window manager it draws one frame and no more, because it waits to be
  told its window is shown. Neither happens on a desktop; both took an
  hour to find here, and say how young the Linux side is.
- **The documentation is the examples.** Every API used here was found by
  reading `examples/` and the source in the registry.

## Verdict so far

Nothing here speaks against GPUI: the two things a chat client leans on
hardest (a long list of rich text, and a picture that changes every frame)
work with little code. What is open is speed on real hardware, Windows,
and the keys under Wayland, in that order. The next step is to run
`--auto` on a Linux desktop and on Windows.
