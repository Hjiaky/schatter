# Trying it on a real machine

Everything in [RELEASE.md](RELEASE.md) was tried by scripts on machines
without a graphics card, and the Windows build under Wine and on
GitHub's Windows runner. This page
is for a person at a real desktop: what to install, and what to look at
first, in the order of what is least known. An hour covers it.

## What to install

The desktop app (Electron) is not touched and goes on working beside it.
On its first start the program takes over the desktop app's identity,
servers, settings and picture (README, "Moving from the desktop app") and
says at the top of the window what it took. To try without that, or to
start over, give it a folder of its own:
`SCHATTER_NATIVE_DIR=/tmp/schatter-try schatter-native`.

**Linux** (needs PipeWire or ALSA, and a desktop with X11 or Wayland):

```sh
# Debian, Ubuntu
sudo apt install ./schatter-native-<version>-amd64.deb
# anywhere else: unpack and run
tar xf schatter-native-<version>-linux-x86_64.tar.gz
./schatter-native-<version>/bin/schatter-native
```

Both are made here from a release build: `cargo build --release --locked`
in `native/`, then `packaging/linux.sh <version> <folder>`.

**Windows** (10 or 11): the installer
`schatter-native-<version>-windows-x86_64-setup.exe`, or the program alone
(`…-windows-x86_64.exe`). Both come from the "native" workflow on GitHub
(Actions → native → Run workflow, with "windows" ticked; the files are
under the run's artifacts). They are built on Windows with its own
compiler; the build made on Linux for Wine is not one to hand out (it
needs three libraries of its compiler beside it). The files are not
signed unless the repository has a signing key, so Windows asks once
whether to run them.

**The server.** A Schatter server one is on already, or one at home for
the trial: in the repository, `pnpm --dir client build`, then
`cargo run --release`. It listens on port 4747 and prints a claim link at
its first start; the token at the end of that link makes one its owner:
`schatter-native --address http://localhost:4747 --claim TOKEN --name You`.
A second person for calls and screens can be the web client in a browser
at the same address, with an invite made from the server's menu.

**If something goes wrong.** Start it from a terminal with `--trace`: it
prints what happens, a line each. That output, the system, and what was
on the screen are what a report needs. The program's files are in
`~/.config/schatter-native` (Windows: `%APPDATA%\Schatter\native`).

## What to look at, in this order

Each line: what to do, and what should be seen. What is marked **never
run** has only been compiled and tested in parts.

### 1. A graphics card (Linux and Windows)

1. Start the program. The window should be smooth when dragged and
   resized, and a long channel should scroll without tearing.
2. Join a voice channel and share a screen. Under the share, the line of
   detail says the size, pictures a second, the rate, and whether the
   graphics card encodes ("GPU") or the processor.
   Settings → Screen sharing has the switch for it ("Encode shares on
   the graphics card"). **Never run on a graphics
   card:** VA-API (Linux) and Media Foundation (Windows) encoding.
   Switch it on and off while sharing: the share should go on, and the
   detail line should change.
3. Have someone share to you (the web client in a browser will do) and
   watch at 1080p, then filling the window. Look at the processor in the
   system's monitor: without a graphics card it is about 35 to 45 % of
   one core for one screen at 30 a second; with one it should be less.
4. Watch two or more screens at once.

### 2. Windows itself

Its tests, a toast, the tray, the window and the installer ran on GitHub's
Windows runner in December 2026: a server without a graphics card, sound
or anyone at it. **Never run** on a Windows desktop someone uses; the sound
of a share and an update from start to end never on Windows at all (the
update ran under Wine).

1. The installer: installs without asking for an administrator, puts an
   entry in the Start menu, and the uninstaller takes everything away
   but one's own files.
2. First start: the window appears, fonts are sharp, the symbol before
   "Guests" in the member list is a small triangle and not a box.
3. Start it a second time: no second window opens; the first comes to
   the front.
4. The tray: an icon is there; its menu mutes, shows the window and
   quits. Closing the window keeps it in the tray if that is set.
5. A message while the window is in the background: a toast appears,
   and a click on it opens that channel. The taskbar entry flashes.
6. Sharing: the picker offers each monitor and each window.
   - a whole monitor; a second monitor if there is one;
   - a single window, also while it is moved and resized;
   - with "sound of the screen" on: the other side hears what the
     machine plays, and not one's own voice twice;
   - the pointer is in the picture;
   - lock the screen or let it sleep, come back: the share goes on or
     says plainly that it ended.
7. The keys for mute and deafen, as set in the settings, while a game
   or another program is in front.
8. A file sent and a file saved: the system's own dialogs open; a save
   offers the Downloads folder.
9. An update: if the server offers a newer version, "Update" downloads
   and installs it and the program starts again.

### 3. Linux on a real desktop

1. **Sharing under Wayland** (GNOME, KDE): the desktop's own dialog
   asks what to share. A monitor, then a single window (**never run**:
   no window was ever shared under Wayland), a window that changes its
   size. The pointer should be in the picture.
2. Sharing with the screen's sound (`share-sound.sh` explains what is
   set up for it).
3. Hover over messages and move between them quickly: the row's
   highlight and its small toolbar follow the pointer and none stays
   behind. (Fixed for Wayland without a graphics card; not seen on
   GNOME or KDE.)
4. A second monitor with another scale (100 % and 200 %): move the
   window across; text stays sharp on both.
5. The tray icon, a notification and a click on it, the global keys
   (on Wayland through the desktop's portal: it asks once).
6. An input method or a keyboard layout other than the usual, in the
   message field: dead keys, an emoji picker of the system.
7. A touchscreen, if there is one: scrolling, and the picture viewer
   (zoom with two fingers is not made yet).

### 4. Guest mode, with two people

1. As the owner: Server settings → "Guest mode". It asks whether those
   who are guests now become members and whether to make a lobby.
2. Someone new comes with an invite: they see the lobby and nothing else,
   its chat is open, and nothing said before they came is in it. No
   paper clip, no Share button, no games.
3. They join the lobby's voice and are heard.
4. A moderator opens their card: "Make member". Their other channels
   and the older messages appear at once.
5. As an admin: Files → "All channels" lists every channel's files.

### 5. Everything else, as one uses it

A normal evening is the best test: text with pictures, links and code,
replies and reactions, a call of several people for an hour, the
soundboard, a film in a message (H.264, VP9 and AV1 play in place; HEVC
is a file to download), a game at a table, a direct message, a second
server. What to watch for is what the desktop app does and this does
not, or does worse; [INVENTORY.md](INVENTORY.md) lists thing by thing
what is meant to be there.

## What is known and need not be reported

RELEASE.md, "What it does not do yet", "Where it differs" and "Known to
be wrong". In short: no HEVC films; AV1 films above 360p fall behind
their sound on a slow machine; six screens are watched at once at most;
two-finger zoom in the viewer is missing.
