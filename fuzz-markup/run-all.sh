#!/bin/sh
# The long runs of review 23, each for $1 seconds (default 1260), side by side.
set -u
T=${1:-1260}
cd "$(dirname "$0")"
mkdir -p logs
(cd rust && cargo +nightly fuzz run --fuzz-dir . markup_parse --features fuzz corpus/markup_parse -- \
  -max_total_time=$T -max_len=40000 -timeout=2 -dict=fuzz.dict -report_slow_units=1 -print_final_stats=1 \
  > ../logs/rust-markup_parse.log 2>&1) &
(cd ts && node fuzz-markup.mjs $T > ../logs/ts-markup.log 2>&1) &
(cd ts && node differential.mjs $T > ../logs/differential.log 2>&1) &
(cd ts && node fuzz-copy.mjs $T > ../logs/ts-copy.log 2>&1) &
(cd ts && node --import ./loader.mjs fuzz-look.mjs $T > ../logs/ts-look.log 2>&1) &
wait
