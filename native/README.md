# Schatter, native

Schatter as a desktop program written in Rust: text, voice and screen
sharing, without a browser inside. It looks and works like the web client
(the same themes, layout, words in English and German, and most of its
features) and talks to the same servers. Version **0.1.1**. What it does and does not do yet is in
[RELEASE.md](RELEASE.md), and thing by thing against the Electron client in
[INVENTORY.md](INVENTORY.md); where it looks other than the web client, and why, in
[LOOK.md](LOOK.md) (`./compare.sh` photographs both side by side). What a person at a real
desktop should try first, on Windows and with a graphics card, is in [TRY.md](TRY.md).

![The native client watching a screen shared from a browser](screenshot.png)

It is a window (drawn with [Rune](https://github.com/anomalyco/rune)) on
[`schatter-core`](../core), which does the talking to the server, and five
small crates of its own. The words come
from the web client (`client/src/locales`, read at build time, with
`locales/` for what only this program says), and so do the icons and the
emoji list.

| | |
|---|---|
| `src/` | the program: `ui.rs` and `ui/` the window (one file per part of the web client: rail, sidebar, chat, members, screens, dialogs, settings, soundboard, emoji), `net.rs` the thread with the connections, the call and the media (a share's pictures and sound come from `crates/share` and are sent from here), `fetch.rs` pictures, files and uploads, `sounds.rs` the soundboard's sounds, `film/` the sounds or films of messages that play, three at once, each on a thread of its own (`stretch.rs` a sound at another speed with its pitch kept, `mp4.rs` and `mkv.rs` read MP4, in fragments or not, QuickTime, Matroska and WebM, `ogg.rs`, `flac.rs`, `wav.rs` and `mpa.rs` Ogg, FLAC, WAV, MP3 and ADTS, `audio.rs` decodes AAC, MP3, Opus, Vorbis, FLAC and PCM, `heads.rs` bounds what FLAC's and Vorbis' headers would make a decoder allocate; `ui/film.rs` its controls, their speeds and the film large, full screen; `ui/sheen.rs` what moves over a picture out of a case), `store.rs` what is kept between runs, `stage.rs` the pictures of watched screens, `desktop.rs` notifications, tray and keys outside the window (`desktop/windows.rs` on Windows: toasts under the program's own identity, Rune's tray), `toast.rs` what a notification says, cut and as the XML of a toast, `play.rs` a game's panel and invitations (`ui/game.rs` where they are shown), `effects.rs` what the Liquid metal and Clear glass themes draw beyond Rune (`ui/material.rs` marks where), `offer.rs` a newer version a server offers, `update.rs` loading, checking and putting it in place, `changelog.rs` the patch notes, `migrate.rs` and `leveldb.rs` what the desktop app left, taken over on the first start, `icon.rs` the program's icon and its desktop entry, `attention.rs` when the window asks to be looked at (the taskbar entry blinks: the window's mark on X11, a request to the compositor under Wayland, `FlashWindowEx` on Windows), `main.rs` the arguments and the window |
| `crates/audio` | Opus, a mixer with a queue per voice and sound of its own (one after another, or a game's, over each other, and the file of the chat that plays, with its volume and its clock), echo cancellation (WebRTC's AEC3), the sound card (or none), the choice of device, taken in place, and what is done when one is lost (`recover.rs`) |
| `crates/video` | H.264 in and out (OpenH264, out on several threads, `encoder.rs`; encoded by the graphics card instead where that is asked for, VA-API on Linux, Media Foundation on Windows, once it has proved itself, and with every frame checked, `card.rs` and `foreign.rs`), VP8 in and out (`vp8.rs`: the `vp8-encoder` and `vp8-decoder` crates, in Rust) for a viewer who cannot show H.264 and for a browser's screen, VP9 and AV1 for films (`vp9.rs`, `av1.rs`: the `fabric_vp9` and `fabric_av1` crates, in Rust), decoders guarded against hostile streams (a screen's, and a film's H.264, VP8, VP9 or AV1 out of its container), screen capture: X11 (screen, monitor, window, pointer), Wayland (the desktop's portal and PipeWire), Windows (Windows.Graphics.Capture, else DXGI desktop duplication, else GDI); `--example measure` times each step |
| `crates/share` | a screen shared, for any program: it knows nothing of Schatter. Asked for a share (what, with the pointer or not, with whose sound), told how (how often, how large, at what bit rate, in what, sharp or moving, on the graphics card or not) and told again while it runs, it looks at the screen on a thread of its own and hands back encoded pictures (and says which are whole ones), a small one for whoever shares, what it did once a second, and the screen's sound in frames of 20 ms (Linux: a PipeWire sink of its own that other programs are linked into, and what plays now; Windows: WASAPI's process loopback) |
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
| `identity.json` | the first identity: the key, sealed with the system's keyring where there is one (the Secret Service on Linux, DPAPI on Windows), else in the file the web client exports and imports, readable by you only; to be the same person elsewhere, export it in Settings → Profile; it goes to every server no other identity was chosen for; one whose key the keyring does not give stays as it is, and the window says so; a file that cannot be read is moved to `identity.unreadable.<ms>.json` and a new identity is made; one replaced by a file at the first start is kept as `identity.previous-<first 8 of its key>.json` |
| `identities/<first 16 of its key>/` | the other identities (16 at most), each with its `identity.json`, its picture and its card's: made new or imported in Settings → Profile, or made for a server when it is added; one is chosen per server (`server.json`'s `who`) |
| `identity.keyring.json` | nobody's: an identity of no use, sealed with the key a keyring was given; opened again after the computer was restarted (on Windows: the program), it shows that the keyring keeps the key, and only then yours are sealed |
| `opened/` | the last picture opened from the picture viewer in the system's own viewer: fetched again and checked, never an address with the file key; emptied before the next one is kept |
| `server.json` | the servers in the rail, in their order, each with the key it had on the first visit, and which identity goes to each where it is not the first (`who`) |
| `settings.json` | the settings: theme, accent (`hue` 0 to 360, `chroma` 0 to 0.3), language, sounds, notifications (also for reactions: `notify_reactions`), what makes the window ask to be looked at in the background (`attention`: `join`, `dm`, `poke`, `stream`, `leave`), less motion (`less_motion`), devices, keys, screen sharing, volumes, whether the members list and its guests are open |
| `read.json` | for servers that keep no read position of their own: how far each channel was read, by the server's key (what the web client keeps in the browser); a server taken off the list takes its marks |
| `sealed-dms` | whom direct messages go to encrypted from now on, whatever a server says: a line for each server, its key and the first 16 digits of theirs, and one more (`=`) with those of the conversations; written by the core, and kept when a server is taken off the list ([docs/design/dm-encryption.md](../docs/design/dm-encryption.md)) |
| `channels/` | what this program is in encrypted channels and the keys of what it can read there, a folder for each server and identity (`schatter_core::Devices`), sealed with a key that lies beside them in `channels/identity.json`: nobody's identity, whose secret is that key, so it is sealed with the keyring, and laid open, together with yours. Not for a backup: an older copy is of no use and confuses the channels. Stays when a server is taken off the list: one can be there again, and the history with it; goes when one leaves the server, or forgets the identity (then on every server). Where the keyring does not give the key, all of it is left alone and encrypted channels say so; one that does not read is moved to `channels.unreadable.<ms>` |
| `voice.json` | the voice gate: when the microphone is sent (`voice`, only while a voice is heard, the default; or `always`), the level that opens the gate (`threshold`, in dB from -70 to -10, default -45, the web client's; what an older version kept as `sensitivity`, a step of 4 dB from -5 to 10, is read as its level), whether noise is taken out (`clean`), whether a quiet voice is raised (`level`), how long it stays open after the voice (`hold`, in ms: 100 to 1500 in steps of 50, default 300) |
| `sounds.json`, `sounds/` | one's own sounds of the soundboard |
| `avatar` | one's picture, as it is sent to servers |
| `card` | the picture behind one's card, as it is sent to servers; empty where it was taken away (then servers are told there is none), absent where nothing was decided here (then what servers hold stays) |
| `toast-icon.png` | on Windows, the mark, as the picture beside a toast: a file Windows reads from the registry (`HKCU\Software\Classes\AppUserModelId\de.schatter.native`, which the program writes at each start and the uninstaller takes away) |
| `pasted/` | pictures pasted from the clipboard into a message, to be sent from; cleared a day later |
| `update/` | on Windows, an update while it is loaded (beside the AppImage on Linux: `.schatter-native-update`); removed at the next start |

**Moving from the desktop app.** On its first start (no `identity.json`
yet) the program takes over what the desktop app left on this machine:
the identity, the servers in their order with the key each had, the
settings that mean the same here, and one's picture. It reads them from
the desktop app's folder (`~/.config/Schatter`, `%APPDATA%\Schatter`;
`SCHATTER_DESKTOP_DIR` names another; with `SCHATTER_NATIVE_DIR` and
without it, nothing is looked for) and never writes there: the desktop
app goes on working as before. What was taken (also one's own sounds of
the soundboard, from its IndexedDB), and what was not, is said at the top
of the window. Where the folder does not read, the window says why; the
identity then moves by hand: Settings → Profile → Export to a file in the
desktop app, Settings → Profile → Replace with a file… here. The same goes
for a desktop app that sealed its key with the system's keyring, which only
that app can open: the first start says whose identity it is, and once its
exported file is chosen there, the servers and the picture come along. Until
you have a name here, every start says so again.

**The keyring.** One random key is kept by the system's keyring, and the
files of your identities are sealed with it. What lies on the disk, or in a
backup of it, is then of no use without your login; any program you run
yourself can still ask the keyring as this one does. Files from before are
sealed once the computer was restarted after the update (on Windows: the
program): the first start gives the keyring a key and seals nothing but an
identity that is nobody's with it (`identity.keyring.json`), and only when that
opens again after everything the keyring had in its memory is gone is it known
to keep what it is given. Until then
the settings say that your key lies there as it is. A keyring that wants a
password for it does not count: nobody has to enter one. If yours is locked
later, you are offered to switch the sealing off, as Settings → Profile does
(`keyring.json` keeps that), and your keys lie there as they are. A folder named by
`SCHATTER_NATIVE_DIR` is not sealed, since it may go to another computer
(`SCHATTER_KEYRING=on` seals there too). Keep an exported file with a
password somewhere else: it is the only way back if this computer or its
keyring is lost.

**Updates.** When a server one is on offers a newer release of this
program, a line at the top of the window says so, as in the desktop app.
An AppImage in a folder it may write to, and a copy the Windows installer
put in place, load it on Update, check it, and ask before they restart
into it; anything else opens the download in the browser. Only a package
signed with Schatter's release key is an update: a server passes packages
on and is trusted with none, and one without that signature is not even
mentioned ("Packages" below). What is checked
is in `src/update.rs` and `docs/ARCHITECTURE.md` → "Desktop app
download". After an update the first start offers what changed (Settings
→ About, the patch notes the web client shows).

On Windows a screen or window is captured with Windows.Graphics.Capture
(Windows 10 1903 and later; a window alone, without what lies over it),
else with DXGI desktop duplication (Windows 8 and later, screens only),
else with GDI; `SCHATTER_CAPTURE=wgc`, `dxgi` or `gdi` takes one of them
only. The screen's sound there is what every other program plays
(WASAPI's process loopback, Windows 10 2004 and later), so that the call's
voices are not sent back; on an older Windows it is all that the output
device plays, the call's voices included. On Linux, sharing the screen's sound needs PipeWire with `pactl`,
`pw-link`, `pw-dump` and `parec` (`pipewire-pulse`, `pulseaudio-utils`);
without them the screen is shared without sound. Whether it is text or a
game is asked when a share starts, as on the web; what is shown (the whole
screen, a monitor, a window), the pointer and the sound are in the same
menu, under "Screen, pointer and sound", and on a right click on the Share
button of the voice panel, also while the screen is shared: the share
follows. Under Wayland the screen
is chosen in the desktop's own dialog (the portal), which remembers the
choice where the desktop can (the menu has "Ask me which screen again"). On Linux the same menu
lists, under the sound, the programs that play some: every program is
heard, or the ones ticked there (kept as `share_programs` in
`settings.json`, by the names the programs gave the sound system). A share
that runs takes a new choice within a moment, without starting again. On
Windows it is all that is played, or nothing.

A share is encoded by the processor (OpenH264, on up to four threads:
about 1080p at 60 pictures a second is what four cores at 2 GHz do). When someone watching
cannot show H.264 (a browser built without it), the server says so and
the share goes on in VP8 for everyone watching, from a whole picture,
without being started again; it stays in VP8 for the rest of the call,
as the web client's does. A server from before that (one that does not
list `codecs`) says nothing of such a viewer: there a share starts in the
codec its offer lists first, as a browser's does. VP8 is encoded by the processor alone, on one
thread, and costs more: here about 17 ms a picture of 720p and 39 of
1080p, where OpenH264 takes 3 and 8 (`tests/speed.rs`), so a share of
1080p in VP8 gives up pictures or size on a slow processor by the same
rule as any share that its processor cannot keep up with. A screen a
browser shares in VP8 is shown as it comes. Settings → Screen sharing
→ "Encode shares on the graphics card" hands it to the card instead, on
Linux through VA-API (Intel, AMD); off unless switched on, and a share
that runs follows the switch. It needs libva and a driver at run time,
none of it to build or to start:

```bash
sudo apt install libva2 libva-drm2 intel-media-va-driver   # or mesa-va-drivers (AMD)
```

Without them, without a card, or when the driver fails, the share is
encoded by the processor as before; the program says why on its standard
error, and the line under one's own share says who encodes it. A card is
not trusted: it is tried with made-up pictures before it encodes a size
for the first time (which holds up the first picture a little), runs on a
thread of its own, and every frame of it is checked and decoded before it
is sent. One that fails any of that is not used again until the program is
started anew, and the program says so. On a machine with two cards the first that encodes is taken;
`SCHATTER_RENDER_NODE=/dev/dri/renderD129` names another.

On Windows the same switch hands a share to the card's encoder through
Media Foundation (the hardware encoder of H.264 the driver registers:
Intel Quick Sync, AMD AMF, Nvidia NVENC), nothing to install. **None of this has run on a
graphics card**: it was written on Linux and run under Wine and on
GitHub's Windows runner, which have none (`docs/ARCHITECTURE.md` →
Known gaps, with what to try on a real machine). There:

```bash
cargo test --locked -p schatter-video --test windows_encoder -- --ignored --nocapture
```

lists the encoders Windows has, holds the card's stream to the contract
of `crates/video/tests/encoders.rs`, times 240 pictures of 1080p at 60,
and opens and closes twenty encoders (`SKIPPED` where Windows lists none).
Media Foundation's own encoder in software, which needs no card, is put in
a card's place by a test of `crates/video/src/mf.rs` (`cargo test -p
schatter-video --lib the_systems_encoder`); a Windows Server needs its
feature "Media Foundation" for that.

**The encoder on the card has run on one card**, a Radeon RX 9070 with
Mesa 26.3 (`docs/ARCHITECTURE.md` → Known gaps). On a Linux machine with
another:

```bash
cargo test --locked -p schatter-video --test encoders -- --nocapture
cargo test --locked --release -p schatter-video --test speed -- --ignored --nocapture the_steps
```

The first holds the card's stream to what the software encoder's is held
to (and prints `SKIPPED` where no card encodes); the second prints how
long a picture takes on each (`--example steady` whether a share keeps its pace). The first also runs the code that drives
the card against a stand-in for libva (`crates/video/tests/libva_stand_in.c`),
for which it needs a C compiler and `libva-dev`; that part needs no card,
and says when it could not be built.
It also runs the code that drives Media Foundation's encoder (its events,
its thread, every wait, and the checks of what it gives back) against a
stand-in made of OpenH264, on any system.

## Packages

The desktop app (Electron) is released as an AppImage for Linux and an
installer for Windows, both for x86_64, with no package for
macOS, no link of its own (`schatter:`) and no start with the desktop.
This program is released as the same two, under the names a server lists
them by, and as three more for Linux. `native.yml` makes them all:

| | | made by |
|---|---|---|
| `schatter-native-<v>-x86_64.AppImage` | one file to start; what a server hands out and a running program replaces itself with | `packaging/linux.sh` |
| `schatter-native-<v>-linux-x86_64.tar.gz` | `bin/` and `share/` under `schatter-native-<v>/`: start `bin/schatter-native` where it lies, or unpack it into a prefix (`tar -C ~/.local --strip-components=1 -xzf …`) | the same |
| `schatter-native-<v>-amd64.deb` | Debian 13, Ubuntu 24.04 and later | the same |
| `schatter-native-<v>-x86_64.rpm` | Fedora, openSUSE | the same |
| `schatter-native-<v>-windows-x86_64-setup.exe` | the installer: for the current user, no administrator; an entry in the Start menu and on the desktop, an uninstaller, listed under the installed programs | `packaging/windows/installer.sh` (NSIS, `schatter.nsi`) |
| `schatter-native-<v>-windows-x86_64.exe` | the program alone, to put anywhere and start | `cargo build --release` |
| `SHA256SUMS`, `schatter-native-<v>.json` | what the files are checked against | `packaging/manifest.sh` |

```bash
cargo build --release --locked
packaging/linux.sh 0.1.0 out [appimagetool]   # the four for Linux; needs dpkg-dev, rpm, imagemagick
packaging/notices.sh THIRD-PARTY-NOTICES.txt   # linux.sh and the installer run this themselves; needs python3
packaging/manifest.sh 0.1.0 out
packaging/try-linux.sh out [dir for screenshots]
```

Every Linux package holds the same tree: the program, its desktop entry
(`packaging/linux/schatter-native.desktop`), the icon in eight sizes from
16 to 512 (`desktop/icons/app.png`, made smaller), what a software centre
shows (`packaging/linux/schatter-native.metainfo.xml`, as
`de.schatter.native`), the licence and the notices of the libraries in the
program (`share/doc/schatter-native/THIRD-PARTY-NOTICES.txt`, some 300 KB
of text, which `packaging/notices.sh` writes from `Cargo.lock` and the
files the crates carry; the installer puts the same file beside the
program, and the uninstaller takes it away; Settings → About names where
it lies). Only the program goes in, some 25 MB
packed; the libraries are the system's. The deb and the rpm name them:
glibc 2.39 (the build machine's, Ubuntu 24.04: an older system starts
none of the four), libstdc++, ALSA, PipeWire's library, and what the
program opens by name once it runs: Vulkan, fontconfig, xkbcommon, and
X11 (libX11, libxcb, libXcursor, libXi) and Wayland, one of which it
uses. The deb recommends what sharing a screen's sound and sharing under
Wayland need. A program started from the AppImage, or from the tarball
where no desktop looks, writes its own entry and icon under
`~/.local/share` at its first start; one a package or a prefix brought an
entry for writes none.

`try-linux.sh` unpacks each of the four into a root of its own, validates
the entry (`desktop-file-validate`) and the metainfo (`appstreamcli`),
measures the icons, checks that the notices are there and name the codecs
and the licences that ask for a notice, checks that the deb's libraries are packages this
system knows, starts each program on a virtual display with a home of its
own, waits for its window, and looks whether it wrote an entry where it
should and none where it should not.

On Windows the program carries its icon and a version in its resources
(`build.rs`: what its properties and the task manager show), and so does
the installer. `setup.exe /S` installs without a window; with `/RUN` it
then starts the program. If the program runs, the installer waits for it
to end, 30 seconds at most without a window (then it ends with 2 and
has changed nothing), and asks with one. What the program keeps stays in
`%APPDATA%\Schatter\native`, also for the program alone, and on uninstall.

**For a program that updates itself.** A server lists the AppImage and the
installer under `native` in `/api/info`, each as `{url, sha256, size,
sig?}` with the hash it took itself and, as `sig`, what the file
`<package>.sig` beside the package holds (`docs/ARCHITECTURE.md` →
"Desktop app download"). An update is taken only if `sig` is the release
key's signature over the lines `schatter-native-v1`, file name, version,
size and SHA-256, as `desktop/update.js` does it for the desktop app with a
first line of its own; the names above are the ones the server and that
check go by. A release carries the same beside the files:
`SHA256SUMS` for all of them, and `schatter-native-<v>.json`,

```json
{"version": "0.1.0",
 "linux":   {"file": "schatter-native-0.1.0-x86_64.AppImage", "sha256": "…", "size": 24795640},
 "windows": {"file": "schatter-native-0.1.0-windows-x86_64-setup.exe", "sha256": "…", "size": …},
 "files":   [{"file": "…", "sha256": "…", "size": …}, …]}
```

which is the server's `native` with the file's name where the server has
an address, and `files` for every file of the release. On Linux the new
AppImage takes the place of the running one; on Windows `setup.exe /S
--updated` (which does what `/RUN` does) is started and the program ends
itself.

**Signing.** The AppImage and the installer are signed with the release
key, the one of the desktop app (`RELEASE_KEY` in `desktop/update.js`, and
in `src/offer.rs`; a test holds the two equal):

```bash
node ../desktop/sign.mjs sign --agent schatter-native-*-x86_64.AppImage schatter-native-*-setup.exe
```

which writes a `.sig` beside each (without `--agent`: the key from a file;
the README of the repository → "Desktop app: releases"). The workflow has
no part in it: sign what it built where the key is, and put the `.sig`
files on the server beside the packages. Without them a browser still
offers the download, and no program updates itself. The deb, the rpm, the
tarball and the program alone have no such signature. On a tag GitHub attests where the files were built
(`gh attestation verify`). The Windows program and installer are signed
(`packaging/windows/sign.ps1`) where the repository has the secrets
`NATIVE_WINDOWS_CERTIFICATE` (a `.pfx`, base64) and
`NATIVE_WINDOWS_CERTIFICATE_PASSWORD`, and left as they are where it has
not; the uninstaller inside the installer stays unsigned either way.

| Key | |
|---|---|
| Enter | send what is written |
| Shift+Enter | a new line |
| Up (in an empty line) | edit one's last message |
| Escape | close what is open (an explanation, a menu, a dialog, the soundboard); stop replying or editing |
| Tab, Shift+Tab | the next and the previous thing that can be pressed or written in: channels, servers, members, reactions and the rest are among them |
| Return or Space | press what has the keys; Return in a dialog's field does what its main button does |
| ↑ ↓ Home End | move in a menu, in a select's list, between the pages of the settings (← → there too); on a slider, ← → move it |
| ← → (in the picture viewer) | the message's picture before or after |
| + − 0 (in the picture viewer) | zoom in, out, or fit the window |
| Space or K, ← →, ↑ ↓, M, F (on a film or its controls, or in its large view) | play or pause, five seconds back or on, louder or quieter, the sound off or on, large and full screen or back, as in a browser's player |
| Ctrl+J | join the voice channel, or leave it |
| Ctrl+Shift+J | go to the next voice channel |
| Ctrl+M / Ctrl+D | mute / deafen |
| Ctrl+G | send the microphone always, or only when I speak |
| Ctrl+E | write an ephemeral message (to whoever is here now, kept by nobody), or stop |
| Ctrl+Shift+S | share the screen, or stop |
| Ctrl+Shift+W | watch the next screen shared that is not watched yet; when every one is, stop watching them all |
| Ctrl+Tab | next text channel |
| Ctrl+Shift+P | the game picked in the Games button's list (pool, at first) for its players at this window, or close the game there is (in pool: the pointer aims, press and pull back to shoot, Escape lets go without shooting; ← → aim, ↑ ↓ or the wheel power, W S or the dot on the cue ball in the panel where the cue strikes it, space shoots; in Schrottdrift: A D walk, W jumps, drag aims, space fires, and the rest is said under the panel) |
| Ctrl+Shift+O | invite this channel to the game picked, over the server, or close the game (and get up from its table) (or the Games button) |
| Ctrl+Shift+G | join the newest game someone invited to in this channel (or the Games button, or the button under the invitation) |
| Ctrl+Shift+K | a game's sounds on or off (or the Games button, or the button above the game) |
| Ctrl+PageDown | next server |
| Ctrl++ (or Ctrl+=) / Ctrl+- | draw what is in the window larger / smaller, in the desktop app's steps (half a level, from -3 to 4); kept |
| Ctrl+0 | draw it as it is |
| Ctrl+, | settings |
| Ctrl+Q | quit |

Push to talk takes a key of one's choice, and mute and deafen can have keys
that work while another program is in front (Settings → Voice): a letter,
a digit or the space bar with Ctrl, Alt or Super, or F1 to F24; they act
only while in a call, as the desktop app's do. The key to talk can work
there as well ("Also while another program is in front"), and any key can
be it: it is looked at and not taken, so a game still gets it. Under
Wayland the desktop has to hand it on (the GlobalShortcuts portal), and
then keeps it from other programs during the call. Everything is also a
button.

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

Two of Rune's crates, `rune` and `rune-image`, are not taken from git but
from a copy at the same commit with three changes to its CPU painter and
its X11 frames, and a fix to how a moving window drawn on the CPU asks
for its next frame on Wayland (`../third_party/rune`, whose `README.md` says what they
are, and `RUNE-CHANGES.md` why): `[patch."https://github.com/anomalyco/rune"]`
in `Cargo.toml`. In `Cargo.lock` those two entries have no `source` line,
and nothing else differs. Moving Rune to another commit means a new copy
with the changes made again (the README says how), and `./rune-tests.sh`
after it.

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
./share-sound.sh                # a screen's sound (of every program, of one picked) and echo in a room, in a real PipeWire
./wayland.sh                    # sharing through the portal, and the window, under Wayland
./wayland-share.sh              # sharing a screen through a real compositor (headless Sway) and its portal; skips where it cannot
./windows.sh                    # the Windows build under Wine
./windows-use.sh [dir]          # the Windows build in use under Wine: text, files, settings, a call, screens, a game, the tray, an update
# on Windows itself: the shell (the identity of toasts, the tray, one instance per directory)
cargo test --bin schatter-native -- --ignored --nocapture desktop::windows
cargo test --test windows_shell -- --ignored --nocapture
# and, from Linux, that all of it builds (and is held to the same lints) for Windows:
cargo clippy --locked --offline --target x86_64-pc-windows-gnu --workspace --all-targets -- -D warnings
# on Windows itself: each way of capturing, the card's encoder, and the screen's sound (needs a sound device)
cargo test -p schatter-video --test windows_capture -- --ignored --nocapture
cargo test -p schatter-video --test windows_encoder -- --ignored --nocapture
cargo test -p schatter-share --lib -- --ignored --nocapture process_loopback
cargo test -p schatter-share --test loopback -- --ignored --nocapture
./screens.sh                    # several monitors, and 1.5 and twice the scale (Xft.dpi), on Xorg's dummy driver
./verify_memory.sh              # the picture cache's memory, measured in the window
./measure.sh                    # what it costs: start, memory, processor, and the web client beside it (17 minutes)
./rune-tests.sh                 # Rune's own tests of the changes in ../third_party/rune, in a checkout of Rune, and its X11 frames on four Xvfb servers
xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p schatter-video --test share_target
xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p schatter-share --test share   # a share end to end, without a server
```

`measure.sh` fills three servers on localhost (a hundred members, a
channel of 3000 messages with pictures, a call of four) and measures the
release build in each state from the outside, then the web client in
Chromium against the same servers: `tests/measure.rs` says how, and
`RELEASE.md` keeps the last table. `MEASURE_QUICK=1` runs a tenth of it
in four minutes, `MEASURE_APP=FILE` another build of the program. It
needs `xvfb openbox xdotool mesa-vulkan-drivers`, and for the web client
what `interop.sh` needs. `MEASURE_DISPLAY=wayland` (with `MEASURE_WEB=0`,
the web client needs X) runs the program as a Wayland client of a
headless Sway (pixman, no graphics card, 1600 × 1000, no `DISPLAY`)
instead of on Xvfb: it needs `sway` and `python3` rather than `xvfb
openbox xdotool`, and `wayland-input.py` gives it keys and the pointer
(a virtual keyboard and pointer) where xdotool would.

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
same person. `shell` (`tests/shell.rs`) runs before it: the keys that zoom,
a second start on the same directory, which ends and shows the window of
the first (also one that was minimised), a start on another directory,
which runs beside it, and a start after the first was killed; and a window
closed to the tray, which the tray's icon shows and hides and a second
start shows. `elsewhere` (`tests/elsewhere.rs`) then holds the key to talk
in a terminal in front of the window: the other in the call hears it, the
terminal gets it, and it is let go of with the window, the lock of the
screen, another layout and the end of the call; then the same as a
stand-in for a Wayland desktop's portal says it. On the way it tests the microphone in the settings, mutes and
turns down the sound of a watched screen, and checks the words a closed
call is explained in. Then `look` (`tests/look.rs`) fills two servers and
goes through the window: formatted messages, a reply, a mention, editing,
a reaction, several lines, the settings, a member's card, adding a server
by its claim, its menu, the file browser (a folder made, a file moved into
it) and the soundboard (a sound renamed, given a colour and a role, taken
away), a guest in the lobby who is made a member and the owner's switch for
guest mode, and a film in a message (`tests/films/look.mp4`): played, its
pictures counted as they move on, paused and played on, shown large and
over by itself. A click on a notification is tested against a stand-in notification
daemon on a bus of its own. It needs `xvfb openbox xdotool xclip xterm
x11-xkb-utils gnome-keyring imagemagick mesa-vulkan-drivers dbus` (xclip puts a picture on the
clipboard, to be pasted into a message). `keyring` (`tests/keyring.rs`) runs the
program with GNOME's real keyring on a bus and in a home of its own: open,
locked (the password is typed into the system's own question), gone and set up
anew; and beside a desktop app whose key is sealed. `encrypted` (`tests/encrypted.rs`) makes an
encrypted channel in the window with two or three others on a server started with
`--trial-encrypted-channels` (python3 takes the commits out of its database for one step): letting in, a second
device, a keeper, being taken out and a channel deleted in the middle of typing, a server set back to a
backup, a missing channel, repair, strangers, a removed device. Last, `bots` (`tests/bots.rs`): the
program marks a member as a bot from its menu, presses and types its
commands, and what arrives is read at the bot.

The films and sounds of `tests/films` are made by ffmpeg (H.264 with AAC
in MP4, with Opus in Matroska, with MP3 in QuickTime, one turned on its
side; VP8 with Vorbis in WebM, VP9 with Opus in WebM and MP4, AV1 with
Opus in WebM, MP4 and fragments, of 10 bits, of 4:4:4 and of two sizes,
H.264 with AAC in fragments, with FLAC in Matroska, with PCM in
QuickTime; a tone of 440 Hz in Vorbis, Opus, FLAC and FLAC in Ogg, WAV of
16 and 24 bits and of floats, MP3, ADTS and `.m4a`; and for what is
refused HEVC, AV1 of 12 bits and AC-3 sound); `cargo test --bin schatter-native film::` plays them, cut short,
lying about their sizes, larger than taken, empty and damaged at random
(`FILM_FUZZ_ROUNDS` sets how many times each), and plays a sound of forty
minutes as it is read.

`interop.sh` does the same with the web client in a headless Chromium as
the other participant (25 checks): text both ways, the browser's voice
heard here and this client's tone measured in the browser at 1000 Hz, mute
shown and silent there, the browser's screen watched here in the colours
a browser shows it in (it is sent in VP8, which this client shows as it
comes), its sound played, this client's screen playing in the browser in
H.264, then a second browser that is made to refuse H.264 (its codec
preferences, `refuseH264`) watching as well, upon which the share goes on
in VP8 and both browsers play it, and a game of pool over the server,
which the browser starts and both play shot by shot with the same hash
until the browser switches tables off. It also needs Playwright with Chromium and `pnpm`.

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
not what is kept. `SCHATTER_RETRY_SCALE=<0.001 to 1>` cuts the waits between
the tries at a server that is not there to that part of what they are (the
tries and their number, eight, stay), so that giving up is seen in seconds.
`SCHATTER_TEST_RELEASE_KEY` takes another key than the release key, in a
debug build only, so that tests can sign the packages they offer.
`SCHATTER_CAMERA=test` puts a drawn person in the place of the camera, so
that nothing is asked of a machine that has none; `SCHATTER_V4L2_DIR` names
another directory than `/dev` to look for cameras in.
`--trace` prints one line per event.

`cargo test --release -p schatter-gate -- --nocapture` prints what the gate
lets through of speech and of each noise, against a gate that goes by
loudness alone; `docs/testing.md` keeps what it printed.
