#!/usr/bin/env bash
# The Windows build, run here under Wine: every crate's tests and the
# program's own, the screen captured with GDI (a window painted one colour,
# the whole screen and that window alone), a share of a painted window from
# end to end (crates/share), and the sound devices through
# WASAPI in a PipeWire room whose speakers play into its microphone, with
# echo cancellation.
#
#   apt install mingw-w64 wine wine64 xvfb dbus pipewire pipewire-pulse \
#     wireplumber pulseaudio-utils
#   rustup target add x86_64-pc-windows-gnu
#   ./windows.sh
#
# Also: the program's window is drawn and read back (tests/windows_window.rs),
# the program's identity in the registry and one copy per directory
# (tests/windows_shell.rs), and the installer installs and uninstalls (needs
# nsis and wine32:i386). The program in use, beyond its first screen, is
# windows-use.sh.
#
# What Wine 9 cannot do, and so is not here: the screen's sound (Wine refuses WASAPI's loopback with
# AUDCLNT_E_WRONG_ENDPOINT_TYPE; crates/share/tests/loopback.rs is for a real
# Windows).
set -euo pipefail
cd "$(dirname "$0")"
target=x86_64-pc-windows-gnu

# The test executables, as cargo names them.
tests=$(cargo test --target $target --workspace --no-run --message-format=json 2>/dev/null |
  python3 -c '
import json, sys
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "compiler-artifact" and m.get("profile", {}).get("test") and m.get("executable"):
        print(m["target"]["name"], m["executable"])')
exe() { echo "$tests" | awk -v n="$1" '$1 == n { print $2; exit }'; }

# Windows 10 and later have icuuc.dll, Wine does not; the program takes
# one function of it, which this stand-in has.
shim=target/$target/wine
mkdir -p $shim
x86_64-w64-mingw32-gcc -shared -O2 -o $shim/icuuc.dll packaging/wine/icuuc.c
export WINEDEBUG=-all
# Wine passes the environment on to Windows programs: a bundle of this
# machine's named in SSL_CERT_FILE would be read by rustls-native-certs in
# place of Windows' own store.
unset SSL_CERT_FILE SSL_CERT_DIR
# Wine 9 crashes making its server's directory when there is no
# /run/user/<uid> (a container); give it one.
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
# A Wine directory of its own, made new each run, and made before the
# mingw libraries are in WINEPATH: with them, its 32-bit half loads mingw's
# 64-bit zlib1.dll, and no program starts in it afterwards ("could not load
# kernel32.dll").
export WINEPREFIX=$PWD/$shim/tests
rm -rf "$WINEPREFIX"
wine wineboot --init >/dev/null 2>&1 || true
export WINEPATH="$PWD/$shim;$(ls -d /usr/lib/gcc/x86_64-w64-mingw32/*-posix | head -1);/usr/x86_64-w64-mingw32/lib"

failed=0
run() { echo "== $*"; "$@" || failed=1; }
# (Two crates have tests called hostile: each one of a name is run.)
all() { echo "$tests" | awk -v n="$1" '$1 == n { print $2 }'; }
for name in schatter_audio schatter_video schatter_share schatter_gate schatter_game schatter-native \
  hostile pool schrottdrift video; do
  for test in $(all $name); do
    run wine "$test"
  done
done
# The server Wine started above has no screen: a new one for the window.
wineserver -k 2>/dev/null || true
run xvfb-run -a -s "-screen 0 1280x720x24" wine "$(exe video)" --ignored --nocapture a_painted_window
wineserver -k 2>/dev/null || true
SCHATTER_SHARE_MUST_RUN=1 run xvfb-run -a -s "-screen 0 1280x720x24" wine "$(exe share)" --nocapture
# The program's window read back with GDI, and its identity and one copy
# per directory (the hand-over itself skips where Wine makes a second
# first instance of a named pipe, which the test checks).
for name in windows_window windows_shell; do
  wineserver -k 2>/dev/null || true
  run xvfb-run -a -s "-screen 0 1600x1000x24" wine "$(exe $name)" --ignored --nocapture
done

# The key to talk in other programs: a key pressed is seen down.
wineserver -k 2>/dev/null || true
run xvfb-run -a -s "-screen 0 1280x720x24" wine "$(exe schatter-native)" --ignored --nocapture elsewhere::windows

# The program itself: its window is drawn (the trace counts the frames).
cargo build --locked --target $target --bin schatter-native 2>&1 | tail -1
program=$PWD/target/$target/debug/schatter-native.exe
window() {
  local home log
  home=$(mktemp -d) log=$(mktemp)
  SCHATTER_NATIVE_DIR="Z:${home//\//\\}" timeout 40 xvfb-run -a -s "-screen 0 1280x800x24" \
    wine "$program" --trace >"$log" 2>&1 || true
  grep -q 'TRACE drawn frames=[1-9]' "$log" || { tail -5 "$log"; return 1; }
  echo "the window was drawn"
}
wineserver -k 2>/dev/null || true
run window

# The installer: made, run without questions, found where Windows lists
# programs, and taken away again by its uninstaller. Its stub is a 32-bit
# program, so this needs wine32 (and a Wine directory made with it).
installer() {
  local out=$PWD/target/$target/wine/setup.exe
  local dir='drive_c/users/'$(id -un)'/AppData/Local/Programs/Schatter Native'
  # Without its debug information: the debug build is over a gigabyte.
  local exe=$PWD/target/$target/wine/schatter-native.exe
  x86_64-w64-mingw32-strip -o "$exe" "$program" || return 1
  sh packaging/windows/installer.sh makensis 0.0.1 "$exe" "$out" >/dev/null || return 1
  (
    export WINEPREFIX=$PWD/target/$target/wine/prefix
    rm -rf "$WINEPREFIX"
    # The 32-bit half of Wine does not start with the 64-bit libraries in its path.
    unset WINEPATH
    trap 'wineserver -k 2>/dev/null || true' EXIT
    key='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\SchatterNative'
    xvfb-run -a bash -c "
      set -e
      wine wineboot --init >/dev/null 2>&1 || true
      timeout 180 wine '$out' /S
      test -f \"\$WINEPREFIX/$dir/schatter-native.exe\"
      for word in fabric_av1 fabric_vp9 openh264 'Alliance for Open Media' 'Mozilla Public License'; do
        grep -qF \"\$word\" \"\$WINEPREFIX/$dir/THIRD-PARTY-NOTICES.txt\"
      done
      wine reg query '$key' /v DisplayVersion | grep -q 0.0.1
      find \"\$WINEPREFIX/drive_c\" -name 'Schatter (native).lnk' | grep -q .
      timeout 120 wine \"\$WINEPREFIX/$dir/uninstall.exe\" /S
      sleep 5
      test ! -e \"\$WINEPREFIX/$dir\"
      ! wine reg query '$key' >/dev/null 2>&1
      ! find \"\$WINEPREFIX/drive_c\" -name 'Schatter (native).lnk' | grep -q .
    " && echo "installed and taken away again"
  )
}
if command -v makensis >/dev/null && [ -e /usr/lib/i386-linux-gnu/wine ]; then
  run installer
else
  echo "SKIPPED: the installer (needs nsis and wine32)"
fi
wineserver -k 2>/dev/null || true

room=$(exe room)
export XDG_CONFIG_HOME=$(mktemp -d)
mkdir -p "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d"
: > "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d/90-enable-all.lua"
run dbus-run-session -- bash -c "
  # What is started here ends here: a sound server left over takes the
  # next run's devices.
  trap 'kill \$(jobs -p) 2>/dev/null' EXIT
  pipewire >/dev/null 2>&1 &
  sleep 1
  pipewire-pulse >/dev/null 2>&1 &
  wireplumber >/dev/null 2>&1 &
  sleep 2
  pactl load-module module-null-sink sink_name=room >/dev/null
  pactl set-default-sink room
  pactl set-default-source room.monitor
  sleep 1
  wineserver -k 2>/dev/null || true
  wine $room --ignored --nocapture
"
exit $failed
