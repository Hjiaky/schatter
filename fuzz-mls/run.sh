#!/bin/sh
# Usage (from fuzz-mls/, after `cargo +nightly fuzz build --fuzz-dir . -O`):
#   ./run.sh <seconds> <target>...
# One after the other, each with what it can use of its input's length. Logs go to logs/, crashes to
# artifacts/<target>/. One thread for the library, or the targets fight over the processors.
secs=$1; shift
cd "$(dirname "$0")" || exit 1
mkdir -p logs
for t in "$@"; do
  case $t in
    commit) len=262144 ;; state) len=786432 ;; stored) len=400000 ;; welcome) len=786432 ;;
    message) len=40000 ;; package) len=4200 ;; *) len=257 ;;
  esac
  mkdir -p "artifacts/$t"
  RAYON_NUM_THREADS=1 "target/x86_64-unknown-linux-gnu/release/$t" "corpus/$t" \
    -artifact_prefix="artifacts/$t/" -max_total_time="$secs" -rss_limit_mb=4096 -timeout=20 \
    -max_len=$len -print_final_stats=1 > "logs/$t.log" 2>&1
  echo "$t: exit $?" >> logs/done
done
