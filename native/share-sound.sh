#!/usr/bin/env bash
# The sound of a shared screen, against a real PipeWire session made here
# for the test: another program plays a tone, which has to come out of the
# sink the share reads (crates/share), and only while that program is picked where not
# every program is; then the whole program shares its screen with the
# sound of another program, and the other participant of e2e.rs has to hear
# that tone. Last, a room: the speakers play into the microphone (a virtual
# sink and its monitor, through ALSA as a sound card is), and echo
# cancellation has to take that out and keep a voice in the room. Needs
# pipewire, pipewire-pulse, pipewire-alsa, wireplumber, pulseaudio-utils,
# dbus, and what e2e.sh needs.
set -euo pipefail
cd "$(dirname "$0")"
cargo test -p schatter-share --lib --no-run
cargo build
cargo test --test e2e --no-run
cargo test -p schatter-audio --release --test room --no-run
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
  cargo test -p schatter-share --lib another_programs_sound_arrives -- --ignored --nocapture
  # One program picked, in a share that runs: heard only while it is.
  cargo test -p schatter-share --lib only_a_picked_programs_sound_arrives -- --ignored --nocapture
  # The whole program sharing its screen with that sound, to a second
  # participant, on a virtual display.
  SCHATTER_E2E_SOUND=1 xvfb-run -a -s "-screen 0 1600x1000x24" bash -c "
    openbox >/dev/null 2>&1 &
    sleep 1
    cargo test --test e2e -- --ignored --nocapture
  "
  pactl load-module module-null-sink sink_name=room >/dev/null
  pactl set-default-sink room
  pactl set-default-source room.monitor
  sleep 1
  cargo test -p schatter-audio --release --test room -- --ignored --nocapture
'
