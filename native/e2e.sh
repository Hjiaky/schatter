#!/usr/bin/env bash
# The end-to-end test, where there is no screen: a virtual X display and a
# window manager (the window is drawn only once it is told it is shown),
# Vulkan on the CPU. Screenshots go to the directory given, if one is.
#
#   apt install xvfb openbox xdotool xclip xterm imagemagick mesa-vulkan-drivers dbus x11-xkb-utils gnome-keyring
#   ./e2e.sh [/tmp/shots]
set -euo pipefail
cd "$(dirname "$0")"
if [ -n "${1:-}" ]; then
  mkdir -p "$1"
  export E2E_SHOTS=$(cd "$1" && pwd)
fi
cargo build
cargo test --test e2e --test look --test bots --test sealed --test encrypted --test camera --test shell --test elsewhere --test keyring --no-run
# A click on a notification, and the tray's menu, with stand-ins for what
# shows them. (The shell's test below brings its own stand-in for the tray,
# on a bus of its own.)
dbus-run-session -- cargo test --bin schatter-native -- --ignored --test-threads=1 a_clicked_notification the_tray
xvfb-run -a -s "-screen 0 1600x1000x24" bash -c '
  openbox >/dev/null 2>&1 &
  sleep 1
  cargo test --bin schatter-native -- --ignored a_share_follows &&
  cargo test --bin schatter-native -- --ignored a_share_goes_to_vp8 &&
  cargo test --bin schatter-native -- --ignored a_window_behind &&
  dbus-run-session -- cargo test --test shell -- --ignored --nocapture &&
  dbus-run-session -- cargo test --test elsewhere -- --ignored --nocapture --test-threads=1 &&
  cargo test --test keyring -- --ignored --nocapture --test-threads=1 &&
  cargo test --test e2e -- --ignored --nocapture &&
  cargo test --test look -- --ignored --nocapture &&
  cargo test --test bots -- --ignored --nocapture &&
  cargo test --test sealed -- --ignored --nocapture &&
  cargo test --test encrypted -- --ignored --nocapture --test-threads=1 &&
  cargo test --test camera -- --ignored --nocapture --test-threads=1
'
