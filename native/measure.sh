#!/usr/bin/env bash
# What the program costs, and the web client in Chromium beside it: start,
# memory and processor in each state (tests/measure.rs says which, and how
# they are measured). About seventeen minutes once it is built, on
# localhost only; the table is printed at the end and RELEASE.md keeps the
# last one. It fails if the program grows where it should not.
#
#   apt install xvfb openbox xdotool mesa-vulkan-drivers
#   ./measure.sh                    the whole of it
#   MEASURE_QUICK=1 ./measure.sh    a tenth of everything, to try the script
#   MEASURE_WEB=0 ./measure.sh      the program alone
#   MEASURE_APP=FILE ./measure.sh   another build of the program
#   MEASURE_ONLY=watch ./measure.sh the program watching screens, no more
#   MEASURE_ONLY=watch+quiet ./measure.sh  the same, and idle and a busy channel
#   MEASURE_JSON=out.json ./measure.sh
set -euo pipefail
cd "$(dirname "$0")"
# The servers carry the web client inside them: it is built first.
if [ "${MEASURE_WEB:-1}" != 0 ] && [ ! -d ../client/dist ]; then
  pnpm --dir ../client install --frozen-lockfile
  pnpm --dir ../client build
fi
if [ "${MEASURE_WEB:-1}" != 0 ] && [ ! -d ../e2e/node_modules ]; then
  pnpm --dir ../e2e install --frozen-lockfile
fi
# The release build: a debug build is several times slower at everything.
# Built where it is run, on the display: built before, it is built again
# there.
xvfb-run -a -s "-screen 0 1600x1000x24" bash -c '
  openbox >/dev/null 2>&1 &
  sleep 1
  cargo test --locked --release --test measure --no-run &&
  timeout 2400 cargo test --locked --release --test measure -- --ignored --nocapture
'
