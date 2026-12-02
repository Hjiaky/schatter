#!/bin/sh
# Usage (from fuzz/, after `cargo +nightly fuzz build -O -a --sanitizer none`):
#   ./run.sh <target> <seconds> [jobs]
# Logs go to logs/<target>/ (fuzz-N.log per job), crashes to artifacts/<target>/.
t=$1; secs=$2; jobs=${3:-1}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/corpus/$t" "$here/artifacts/$t" "$here/logs/$t"
cd "$here/logs/$t" || exit 1
exec env RUST_LOG=off "$here/target/x86_64-unknown-linux-gnu/release/$t" "$here/corpus/$t" \
  -artifact_prefix="$here/artifacts/$t/" -max_total_time="$secs" -rss_limit_mb=4096 -timeout=30 \
  -max_len=16384 -len_control=50 -print_final_stats=1 \
  -jobs="$jobs" -workers="$jobs"
