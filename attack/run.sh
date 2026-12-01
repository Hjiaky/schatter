#!/usr/bin/env bash
# Review 24: hostile clients against a local server. Builds the server and
# the harness, then runs every scenario against a fresh server each time.
# Results: <out>/results.jsonl (one JSON object per measurement), server
# logs: <out>/server-*.log. Usage: attack/run.sh [out-dir] [scenario...]
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-attack/out}
shift || true
mkdir -p "$out"
ulimit -n 20000 2>/dev/null || true
cargo build --release -p schatter-server
(cd attack && CARGO_TARGET_DIR=../target cargo build --release)
bin=target/release/schatter-attack
run() { echo "== $*" >&2; "$bin" "$out" "$@" > "$out/$(echo "$*" | tr ' ' '-').txt" 2>&1 || echo "failed: $*" >&2; }
scenarios=("$@")
if [ ${#scenarios[@]} -eq 0 ]; then
  scenarios=(budgets noop malformed tls pressure voice)
fi
for s in "${scenarios[@]}"; do
  case $s in
    pressure)
      for n in 10 50 200; do run pressure idle $n 30; done
      for n in 10 50 200; do run pressure history $n 30; done
      for n in 10 50 200; do run pressure write $n 30; done
      for n in 10 50; do run pressure upload $n 30; done
      for n in 10 50 100; do run pressure slowread $n 90; done
      for n in 50 200; do run pressure churn $n 30; done
      run pressure idleconn 100 60
      ;;
    voice) run voice 25 ;;
    *) run "$s" ;;
  esac
done
