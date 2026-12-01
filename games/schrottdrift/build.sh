#!/usr/bin/env bash
# Builds the Schrottdrift module and puts it where the native client includes it
# (native/crates/game/modules/schrottdrift.wasm, with its SHA-256 beside it) and where
# the web client's build takes it from (client/src/lib/game/schrottdrift.wasm: the
# client is built from its own directory alone, in Docker too).
#
#   rustup target add wasm32-unknown-unknown
#   games/schrottdrift/build.sh           # build, test, copy
#   games/schrottdrift/build.sh --check   # build twice from nothing, compare with
#                                 # each other and with the committed file
#
# The built module is committed, so that native/ and client/ build without
# the wasm target. It was built with rustc 1.97.0; another compiler may give other
# bytes (and then a different hash, which an invitation names).
set -euo pipefail
cd "$(dirname "$0")"
out=../../native/crates/game/modules
web=../../client/src/lib/game
built=target/wasm32-unknown-unknown/release/schatter_schrottdrift.wasm

cargo test --release --quiet
if [ "${1:-}" = "--check" ]; then
  scratch=$(mktemp -d)
  trap 'rm -rf "$scratch"' EXIT
  for n in 1 2; do
    CARGO_TARGET_DIR="$scratch/$n" cargo build --release --target wasm32-unknown-unknown --quiet
  done
  a=$(sha256sum < "$scratch/1/wasm32-unknown-unknown/release/schatter_schrottdrift.wasm" | cut -d' ' -f1)
  b=$(sha256sum < "$scratch/2/wasm32-unknown-unknown/release/schatter_schrottdrift.wasm" | cut -d' ' -f1)
  c=$(sha256sum < "$out/schrottdrift.wasm" | cut -d' ' -f1)
  d=$(sha256sum < "$web/schrottdrift.wasm" | cut -d' ' -f1)
  echo "first build  $a"
  echo "second build $b"
  echo "committed    $c"
  echo "web client   $d"
  [ "$a" = "$b" ] && [ "$a" = "$c" ] && [ "$a" = "$d" ] && echo "the same" && exit 0
  echo "they differ" && exit 1
fi
cargo build --release --target wasm32-unknown-unknown --quiet
mkdir -p "$out"
cp "$built" "$out/schrottdrift.wasm"
cp "$built" "$web/schrottdrift.wasm"
sha256sum < "$out/schrottdrift.wasm" | cut -d' ' -f1 > "$out/schrottdrift.wasm.sha256"
echo "$(wc -c < "$out/schrottdrift.wasm") bytes, sha256 $(cat "$out/schrottdrift.wasm.sha256")"
