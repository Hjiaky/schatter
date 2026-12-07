#!/usr/bin/env bash
# The web client and this program side by side, in pictures (compare.mjs),
# on a virtual display with a window manager, as e2e.sh has it: three
# servers on localhost, a headless Chromium and this program, for some
# minutes and never more than fifteen.
#
#   apt install xvfb openbox xdotool imagemagick x11-utils mesa-vulkan-drivers
#   pnpm --dir ../client build && (cd .. && cargo build) && cargo build --locked
#   ./compare.sh [dir] [dark|light]
set -euo pipefail
cd "$(dirname "$0")"
export SHOTS=$(mkdir -p "${1:-compare-shots}" && cd "${1:-compare-shots}" && pwd)
export SCHEME=${2:-dark}
xvfb-run -a -s "-screen 0 1600x1000x24" bash -c '
  openbox >/dev/null 2>&1 &
  sleep 1
  node compare.mjs
'
