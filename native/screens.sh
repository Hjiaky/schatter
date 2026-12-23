#!/usr/bin/env bash
# Several monitors and a HiDPI screen, on Xorg with its dummy driver (Xvfb
# keeps no monitors of its own) and a window manager: tests/screens.rs.
#
#   apt install xserver-xorg-core xserver-xorg-video-dummy openbox \
#     x11-xserver-utils xdotool imagemagick mesa-vulkan-drivers
#   ./screens.sh [dir for screenshots]
set -euo pipefail
cd "$(dirname "$0")"
if [ -n "${1:-}" ]; then
  mkdir -p "$1"
  export E2E_SHOTS=$(cd "$1" && pwd)
fi
cargo build
cargo test --test screens --no-run
work=$(mktemp -d)
display=:$((90 + RANDOM % 50))
# Where Xorg takes a configuration of its own from root only (a CI
# runner), SUDO=sudo.
${SUDO:-} Xorg $display -noreset -nolisten tcp -logfile "$work/xorg.log" \
  -config "$PWD/packaging/test/xorg-dummy.conf" >/dev/null 2>&1 &
xorg=$!
trap '${SUDO:-} kill $xorg 2>/dev/null || true' EXIT
export DISPLAY=$display
for _ in $(seq 50); do xrandr >/dev/null 2>&1 && break; sleep 0.2; done
openbox >/dev/null 2>&1 &
sleep 1
cargo test --test screens -- --ignored --nocapture
