#!/usr/bin/env bash
# The sound of a shared screen, against a real PipeWire session made here
# for the test: another program plays a tone, which has to come out of the
# sink the share reads. Needs pipewire, pipewire-pulse, wireplumber,
# pulseaudio-utils and dbus.
set -euo pipefail
cd "$(dirname "$0")"
cargo test --bin schatter-native --no-run
export XDG_RUNTIME_DIR=$(mktemp -d)
# WirePlumber's Bluetooth part ends it where there is no logind (a
# container): without it, the session manager runs and links streams.
export XDG_CONFIG_HOME=$(mktemp -d)
mkdir -p "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d"
: > "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d/90-enable-all.lua"
dbus-run-session -- bash -c '
  pipewire >/dev/null 2>&1 &
  sleep 1
  pipewire-pulse >/dev/null 2>&1 &
  wireplumber >/dev/null 2>&1 &
  sleep 2
  cargo test --bin schatter-native another_programs_sound_arrives -- --ignored --nocapture
'
