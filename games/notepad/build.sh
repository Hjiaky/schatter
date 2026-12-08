#!/usr/bin/env bash
# Builds the notepad module and puts it where the native client's tests take
# it from (native/crates/game/modules/notepad.wasm, with its SHA-256 beside
# it). Not into client/: the web client does not run apps. Not into `GAMES`
# either: it is an app for the apps folder, not a game that comes with the
# program.
#
#   rustup target add wasm32-unknown-unknown
#   games/notepad/build.sh           # test, build, copy
#   games/notepad/build.sh --check   # build twice from nothing, compare with
#                                    # each other and with the committed file
#
# The built module is committed, so that native/ builds without the wasm
# target. It was built with rustc 1.97.0; another compiler may give other
# bytes (and then a different hash).
set -euo pipefail
cd "$(dirname "$0")"
out=../../native/crates/game/modules
built=target/wasm32-unknown-unknown/release/schatter_notepad.wasm

cargo test --release --quiet
if [ "${1:-}" = "--check" ]; then
  scratch=$(mktemp -d)
  trap 'rm -rf "$scratch"' EXIT
  for n in 1 2; do
    CARGO_TARGET_DIR="$scratch/$n" cargo build --release --target wasm32-unknown-unknown --quiet
  done
  a=$(sha256sum < "$scratch/1/wasm32-unknown-unknown/release/schatter_notepad.wasm" | cut -d' ' -f1)
  b=$(sha256sum < "$scratch/2/wasm32-unknown-unknown/release/schatter_notepad.wasm" | cut -d' ' -f1)
  c=$(sha256sum < "$out/notepad.wasm" | cut -d' ' -f1)
  echo "first build  $a"
  echo "second build $b"
  echo "committed    $c"
  [ "$a" = "$b" ] && [ "$a" = "$c" ] && echo "the same" && exit 0
  echo "they differ" && exit 1
fi
cargo build --release --target wasm32-unknown-unknown --quiet
mkdir -p "$out"
cp "$built" "$out/notepad.wasm"
sha256sum < "$out/notepad.wasm" | cut -d' ' -f1 > "$out/notepad.wasm.sha256"
echo "$(wc -c < "$out/notepad.wasm") bytes, sha256 $(cat "$out/notepad.wasm.sha256")"
