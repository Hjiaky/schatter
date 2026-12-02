#!/usr/bin/env bash
# Verification of R15-1 (docs/review/verify-08-native-memory.md): the real
# program on a virtual display, its picture cache measured.
#
#   apt install xvfb openbox mesa-vulkan-drivers
#   ./verify_memory.sh
set -euo pipefail
cd "$(dirname "$0")"
cargo build
cargo test --test verify_memory --no-run
xvfb-run -a -s "-screen 0 1600x1000x24" bash -c '
  openbox >/dev/null 2>&1 &
  sleep 1
  cargo test --test verify_memory -- --ignored --nocapture --test-threads=1
'
