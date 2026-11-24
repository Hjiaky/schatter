#!/usr/bin/env bash
# The Windows build, run here under Wine: the crates' tests, the screen
# captured with GDI (a window painted one colour, the whole screen and that
# window alone), and the sound devices through WASAPI in a PipeWire room
# whose speakers play into its microphone, with echo cancellation.
#
#   apt install mingw-w64 wine wine64 xvfb dbus pipewire pipewire-pulse \
#     wireplumber pulseaudio-utils
#   rustup target add x86_64-pc-windows-gnu
#   ./windows.sh
#
# Not here: the program itself (it needs icuuc.dll, which Windows 10 and
# later have and Wine does not), and the screen's sound (Wine 9 refuses
# WASAPI's loopback: AUDCLNT_E_WRONG_ENDPOINT_TYPE); tests/loopback.rs is
# for a real Windows.
set -euo pipefail
cd "$(dirname "$0")"
target=x86_64-pc-windows-gnu
cargo test --target $target --workspace --no-run
exe() { ls -t target/$target/debug/deps/"$1"-*.exe | head -1; }
export WINEDEBUG=-all
export WINEPATH="$(ls -d /usr/lib/gcc/x86_64-w64-mingw32/*-posix | head -1);/usr/x86_64-w64-mingw32/lib"
# Wine 9 crashes making its server's directory when there is no
# /run/user/<uid> (a container); give it one.
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
wine wineboot --init >/dev/null 2>&1 || true

failed=0
run() { echo "== $*"; "$@" || failed=1; }
for crate in schatter_audio schatter_video schatter_gate; do
  run wine "$(exe $crate)"
done
run wine "$(exe hostile)"
run wine "$(exe video)"
run xvfb-run -a -s "-screen 0 1280x720x24" wine "$(exe video)" --ignored --nocapture a_painted_window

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
