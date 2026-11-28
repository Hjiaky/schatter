#!/usr/bin/env bash
# The native client and the web client together in one voice channel, where
# there is no screen: a virtual X display and a window manager (the window is drawn
# only once it is told its window is shown), a headless Chromium for the web
# client. Builds what is missing, then runs interop.mjs. Screenshots of both
# sides and the logs go to the directory given, if one is.
#
#   apt install xvfb openbox xdotool imagemagick mesa-vulkan-drivers
#   ./interop.sh [/tmp/shots]
#
# Exits with 1 if a check failed. A check that cannot be made here (a
# Chromium without H.264) is printed as "skipped: <why>" and fails nothing.
set -euo pipefail
cd "$(dirname "$0")"
args=()
if [ -n "${1:-}" ]; then
  mkdir -p "$1"
  dir=$(cd "$1" && pwd)
  args=(--shots "$dir" --keep-logs "$dir")
fi
# The server carries the web client inside it: the client is built first.
if [ ! -d ../client/dist ]; then
  pnpm --dir ../client install --frozen-lockfile
  pnpm --dir ../client build
fi
(cd .. && cargo build -p schatter-server)
cargo build
# What was just built is what is tested, whatever else lies in target/.
export SCHATTER_BIN=${SCHATTER_BIN:-$PWD/../target/debug/schatter}
export SCHATTER_NATIVE_BIN=${SCHATTER_NATIVE_BIN:-$PWD/target/debug/schatter-native}
xvfb-run -a -s "-screen 0 1600x1000x24" bash -c '
  openbox >/dev/null 2>&1 &
  sleep 1
  exec node interop.mjs "$@"
' interop "${args[@]}"
