#!/usr/bin/env bash
# Runs the spike where there is no screen and no desktop: a virtual X
# display, a window manager (GPUI draws only once it is told its window is
# shown, which takes one), Vulkan on the CPU, a session bus with a stand-in
# for the panel that shows tray icons, and another program to have the
# focus while the global key is pressed. Screenshots and the report go to
# the directory given.
#
#   apt install xvfb openbox imagemagick mesa-vulkan-drivers x11-apps \
#       xdotool dbus-x11 python3-dbus python3-gi
#   ./run-headless.sh /tmp/shots
set -euo pipefail
out=$(mkdir -p "${1:?where to put the screenshots}" && cd "$1" && pwd)
cd "$(dirname "$0")"
cargo build --release
export OUT=$out
xvfb-run -a -s "-screen 0 1600x1000x24" dbus-run-session -- bash -c '
  openbox >/dev/null 2>&1 &
  "${PYTHON:-python3}" headless/tray_host.py "$OUT/tray.txt" 17 &
  sleep 1
  ./target/release/schatter-gpui-spike --auto > "$OUT/report.txt" 2> "$OUT/log.txt" &
  app=$!
  at() { while [ "$SECONDS" -lt "$1" ]; do sleep 0.2; done; }
  at 5;  import -window root "$OUT/still.png"
  at 10; import -window root "$OUT/scrolling.png"
  # Another program gets the focus; the key is pressed there.
  xclock & sleep 1
  xdotool search --sync --class xclock windowfocus
  echo "focus is on: $(xdotool getwindowfocus getwindowname)" > "$OUT/key.txt"
  xdotool key ctrl+shift+m
  at 16; import -window root "$OUT/video-muted.png"
  at 23; import -window root "$OUT/both.png"
  wait $app || true
  kill %1 %2 %4 2>/dev/null || true
'
cat "$out/report.txt" "$out/key.txt" "$out/tray.txt"
