#!/usr/bin/env bash
# Builds the pool module and puts it where the native client includes it
# (native/crates/game/modules/pool.wasm, with its SHA-256 beside it) and where
# the web client's build takes it from (client/src/lib/game/pool.wasm: the
# client is built from its own directory alone, in Docker too).
#
#   rustup target add wasm32-unknown-unknown
#   games/pool/build.sh           # build, test, copy
#   games/pool/build.sh --check   # build twice from nothing, compare with
#                                 # each other and with the committed file
#
# The built module is committed, so that native/ and client/ build without
# the wasm target. It was built with rustc 1.97.0; another compiler may give other
# bytes (and then a different hash, which an invitation names).
set -euo pipefail
cd "$(dirname "$0")"
out=../../native/crates/game/modules
web=../../client/src/lib/game
built=target/wasm32-unknown-unknown/release/schatter_pool.wasm

cargo test --release --quiet
if [ "${1:-}" = "--check" ]; then
  scratch=$(mktemp -d)
  trap 'rm -rf "$scratch"' EXIT
  for n in 1 2; do
    CARGO_TARGET_DIR="$scratch/$n" cargo build --release --target wasm32-unknown-unknown --quiet
  done
  a=$(sha256sum < "$scratch/1/wasm32-unknown-unknown/release/schatter_pool.wasm" | cut -d' ' -f1)
  b=$(sha256sum < "$scratch/2/wasm32-unknown-unknown/release/schatter_pool.wasm" | cut -d' ' -f1)
  c=$(sha256sum < "$out/pool.wasm" | cut -d' ' -f1)
  d=$(sha256sum < "$web/pool.wasm" | cut -d' ' -f1)
  echo "first build  $a"
  echo "second build $b"
  echo "committed    $c"
  echo "web client   $d"
  [ "$a" = "$b" ] && [ "$a" = "$c" ] && [ "$a" = "$d" ] && echo "the same" && exit 0
  echo "they differ" && exit 1
fi
cargo build --release --target wasm32-unknown-unknown --quiet
mkdir -p "$out"
cp "$built" "$out/pool.wasm"
cp "$built" "$web/pool.wasm"
sha256sum < "$out/pool.wasm" | cut -d' ' -f1 > "$out/pool.wasm.sha256"
echo "$(wc -c < "$out/pool.wasm") bytes, sha256 $(cat "$out/pool.wasm.sha256")"
