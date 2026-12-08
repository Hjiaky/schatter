#!/usr/bin/env bash
# The end-to-end test, where there is no screen: a virtual X display and a
# window manager (the window is drawn only once it is told it is shown),
# Vulkan on the CPU. Screenshots go to the directory given, if one is.
#
#   apt install xvfb openbox xdotool imagemagick mesa-vulkan-drivers dbus
#   ./e2e.sh [/tmp/shots]
set -euo pipefail
cd "$(dirname "$0")"
if [ -n "${1:-}" ]; then
  mkdir -p "$1"
  export E2E_SHOTS=$(cd "$1" && pwd)
fi
cargo build
# The bot whose panel is drawn (bots/example), in the workspace above.
cargo build --manifest-path ../Cargo.toml -p schatter-example-bot
cargo test --test e2e --test look --no-run
# A click on a notification, and the tray's menu, with stand-ins for what
# shows them.
dbus-run-session -- cargo test --bin schatter-native -- --ignored --test-threads=1 a_clicked_notification the_tray
xvfb-run -a -s "-screen 0 1600x1000x24" bash -c '
  openbox >/dev/null 2>&1 &
  sleep 1
  cargo test --test e2e -- --ignored --nocapture &&
  cargo test --test look -- --ignored --nocapture
'
