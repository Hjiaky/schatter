#!/usr/bin/env bash
# Sharing the screen under Wayland, as the program does it: it asks the
# desktop's portal (the real xdg-desktop-portal) and reads the PipeWire
# stream it is handed. Where a compositor's backend would let the person
# choose and record the screen, tests/portal.rs serves a stand-in: a
# compositor needs a GPU's render node to hand the portal a screen. The
# stream is a GStreamer pipeline of one colour.
#
# Then the program's window, drawn as a Wayland client into a headless Sway
# (no X, no GPU) and read back with grim; and the pointer moved over its
# message list by wayland-input.py, to see that a row's hover fill and
# toolbar go once the pointer has left the row (tests/hover.rs).
#
#   apt install xdg-desktop-portal pipewire wireplumber dbus \
#     gstreamer1.0-pipewire gstreamer1.0-plugins-base gstreamer1.0-tools \
#     sway grim imagemagick python3
#   ./wayland.sh
set -euo pipefail
cd "$(dirname "$0")"
cargo test -p schatter-video --test portal --no-run
cargo build
cargo test --locked --test hover --no-run
work=$(mktemp -d)
export XDG_RUNTIME_DIR=$work/run XDG_CONFIG_HOME=$work/config
# Where the portal looks for its backends: only the stand-in.
export XDG_DESKTOP_PORTAL_DIR=$work/data/xdg-desktop-portal/portals
mkdir -p "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d" \
  "$XDG_CONFIG_HOME/xdg-desktop-portal" "$work/data/xdg-desktop-portal/portals"
chmod 700 "$XDG_RUNTIME_DIR"
# WirePlumber's Bluetooth part ends it where there is no logind.
: > "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d/90-enable-all.lua"
# The stand-in backend, and the portal told to use it.
cat > "$work/data/xdg-desktop-portal/portals/schattertest.portal" <<CONF
[portal]
DBusName=org.freedesktop.impl.portal.desktop.schattertest
Interfaces=org.freedesktop.impl.portal.ScreenCast
UseIn=schattertest
CONF
cat > "$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf" <<CONF
[preferred]
default=schattertest
CONF
export WORK=$work
dbus-run-session -- bash -c '
  pipewire >/dev/null 2>&1 &
  sleep 1
  wireplumber >/dev/null 2>&1 &
  sleep 1
  gst-launch-1.0 -q videotestsrc pattern=solid-color foreground-color=0xff336699 is-live=true \
    ! video/x-raw,format=BGRx,width=640,height=360,framerate=10/1 \
    ! pipewiresink mode=provide \
      stream-properties="properties,media.class=Video/Source,node.name=schatter-test-screen" \
    >"$WORK/gst.log" 2>&1 &
  export SCHATTER_STREAM_PID=$!
  sleep 2
  SCHATTER_PAINTED=336699 SCHATTER_PORTAL_BIN=/usr/libexec/xdg-desktop-portal \
    cargo test -p schatter-video --test portal -- --ignored --nocapture || {
      tail -n 20 "$WORK/gst.log"
      exit 1
    }
'

# The window under Wayland.
mkdir -p "$work/app"
echo "output HEADLESS-1 mode 1600x1000 bg #222222 solid_color" > "$work/sway"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
  sway -c "$work/sway" >"$work/sway.log" 2>&1 &
sway=$!
helper=
trap 'kill $sway $helper 2>/dev/null || true' EXIT
for _ in $(seq 50); do
  socket=$(ls "$XDG_RUNTIME_DIR" | grep -m1 "^wayland-[0-9]*$" || true)
  [ -n "$socket" ] && break
  sleep 0.2
done
env -u DISPLAY WAYLAND_DISPLAY="$socket" SCHATTER_NATIVE_DIR="$work/app" SCHATTER_AUDIO=null \
  timeout 20 target/debug/schatter-native --trace >"$work/app.log" 2>&1 &
sleep 12
WAYLAND_DISPLAY="$socket" grim "$work/window.png"
colours=$(convert "$work/window.png" -format %k info:)
echo "the window under Wayland: $colours colours"
cp "$work/window.png" "${1:-$work}/wayland-window.png" 2>/dev/null || true
grep -q "^TRACE identity" "$work/app.log"
[ "$colours" -gt 50 ]

# The hover. A Sway of its own, the window all of its output (no border),
# and a virtual pointer; the window above is gone with its Sway.
kill $sway 2>/dev/null || true
wait $sway 2>/dev/null || true
export XDG_RUNTIME_DIR=$work/run-hover
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
cat > "$work/sway-hover" <<CONF
output HEADLESS-1 mode 1600x1000 bg #222222 solid_color
default_border none
default_floating_border none
CONF
env -u DISPLAY WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
  sway -c "$work/sway-hover" >"$work/sway-hover.log" 2>&1 &
sway=$!
socket=
for _ in $(seq 50); do
  socket=$(ls "$XDG_RUNTIME_DIR" | grep -m1 "^wayland-[0-9]*$" || true)
  [ -n "$socket" ] && break
  sleep 0.2
done
[ -n "$socket" ] || { cat "$work/sway-hover.log"; exit 1; }
mkfifo "$work/pointer"
env -u DISPLAY WAYLAND_DISPLAY="$socket" python3 wayland-input.py "$work/pointer" 1600 1000 \
  >"$work/input.log" 2>&1 &
helper=$!
for _ in $(seq 50); do grep -q ready "$work/input.log" && break; sleep 0.2; done
grep -q ready "$work/input.log" || { cat "$work/input.log"; exit 1; }
env -u DISPLAY -u XDG_SESSION_TYPE WAYLAND_DISPLAY="$socket" HOVER_WL_CTL="$work/pointer" \
  HOVER_SHOTS="$work/hover" timeout 600 cargo test --locked --test hover -- --ignored --nocapture
