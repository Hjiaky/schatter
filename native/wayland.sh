#!/usr/bin/env bash
# Sharing the screen under Wayland, as the program does it: it asks the
# desktop's portal (the real xdg-desktop-portal) and reads the PipeWire
# stream it is handed. Where a compositor's backend would let the person
# choose and record the screen, tests/portal.rs serves a stand-in: a
# compositor needs a GPU's render node to hand the portal a screen. The
# stream is a GStreamer pipeline of one colour.
#
#   apt install xdg-desktop-portal pipewire wireplumber dbus \
#     gstreamer1.0-pipewire gstreamer1.0-plugins-base gstreamer1.0-tools
#   ./wayland.sh
set -euo pipefail
cd "$(dirname "$0")"
cargo test -p schatter-video --test portal --no-run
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
  sleep 2
  SCHATTER_PAINTED=336699 SCHATTER_PORTAL_BIN=/usr/libexec/xdg-desktop-portal \
    cargo test -p schatter-video --test portal -- --ignored --nocapture || {
      tail -n 20 "$WORK/gst.log"
      exit 1
    }
'
