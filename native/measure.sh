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
#   MEASURE_DISPLAY=wayland ./measure.sh   the program as a Wayland client of a
#                                   headless Sway (pixman, no graphics card, an
#                                   output of 1600x1000, no DISPLAY so no X11
#                                   to fall back on); the web client, which
#                                   needs X, is left out. Needs sway, swaymsg
#                                   and python3 instead of xvfb, openbox and
#                                   xdotool: keys and the pointer come from
#                                   wayland-input.py. Default is X11, as above.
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
if [ "${MEASURE_DISPLAY:-x11}" = wayland ]; then
  if [ "${MEASURE_WEB:-1}" != 0 ]; then
    echo "MEASURE_DISPLAY=wayland measures the program alone: set MEASURE_WEB=0" >&2
    exit 1
  fi
  work=$(mktemp -d)
  export XDG_RUNTIME_DIR=$work/run
  mkdir -p "$XDG_RUNTIME_DIR"
  chmod 700 "$XDG_RUNTIME_DIR"
  helper=
  trap 'kill $helper $sway 2>/dev/null || true; rm -rf "$work"' EXIT
  # The output is the size of the Xvfb screen; a window is all of it, with
  # no bar and no border, so a place in the window is a place on the output.
  cat > "$work/sway" <<CONF
output HEADLESS-1 mode 1600x1000 bg #222222 solid_color
default_border none
default_floating_border none
CONF
  env -u DISPLAY WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
    sway -c "$work/sway" >"$work/sway.log" 2>&1 &
  sway=$!
  socket=
  for _ in $(seq 50); do
    socket=$(ls "$XDG_RUNTIME_DIR" | grep -m1 "^wayland-[0-9]*$" || true)
    [ -n "$socket" ] && break
    sleep 0.2
  done
  [ -n "$socket" ] || { cat "$work/sway.log"; exit 1; }
  # The program and the test see Wayland and nothing else.
  unset DISPLAY XDG_SESSION_TYPE
  export WAYLAND_DISPLAY=$socket
  export SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock | head -1)
  echo "sway: $(swaymsg -t get_outputs -r | tr -d ' \n' | grep -o '"name":"[^"]*"\|"width":[0-9]*,"height":[0-9]*' | head -3 | tr '\n' ' ')(WLR_RENDERER=pixman, WLR_BACKENDS=headless)"
  mkfifo "$work/keys"
  python3 wayland-input.py "$work/keys" 1600 1000 >"$work/input.log" 2>&1 &
  helper=$!
  for _ in $(seq 50); do grep -q ready "$work/input.log" && break; sleep 0.2; done
  grep -q ready "$work/input.log" || { cat "$work/input.log"; exit 1; }
  export MEASURE_WL_CTL=$work/keys
  cargo test --locked --release --test measure --no-run &&
    timeout 2400 cargo test --locked --release --test measure -- --ignored --nocapture
  exit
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
