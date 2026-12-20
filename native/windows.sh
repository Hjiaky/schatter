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
# What Wine 9 cannot do, and so is not here: draw the program's window
# (not tried since it is drawn with Rune; GPUI's was a stub in Wine), and
# the screen's sound (Wine refuses WASAPI's loopback with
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
export WINEPATH="$PWD/$shim;$(ls -d /usr/lib/gcc/x86_64-w64-mingw32/*-posix | head -1);/usr/x86_64-w64-mingw32/lib"
# Wine 9 crashes making its server's directory when there is no
# /run/user/<uid> (a container); give it one.
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
wine wineboot --init >/dev/null 2>&1 || true

failed=0
run() { echo "== $*"; "$@" || failed=1; }
for name in schatter_audio schatter_video schatter_share schatter_gate schatter-native hostile video; do
  run wine "$(exe $name)"
done
# A Wine that was started without a display stays without one for as long
# as its server runs, and one started on a display keeps to that display:
# each of these begins with a server of its own.
wineserver -k 2>/dev/null || true
run xvfb-run -a -s "-screen 0 1280x720x24" wine "$(exe video)" --ignored --nocapture a_painted_window
wineserver -k 2>/dev/null || true
SCHATTER_SHARE_MUST_RUN=1 run xvfb-run -a -s "-screen 0 1280x720x24" wine "$(exe share)" --nocapture

room=$(exe room)
export XDG_CONFIG_HOME=$(mktemp -d)
mkdir -p "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d"
: > "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d/90-enable-all.lua"
run dbus-run-session -- bash -c "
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
