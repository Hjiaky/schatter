#!/usr/bin/env bash
# Builds the web client's half of encrypted channels and puts it where that
# client's build takes it from (client/src/lib/mls/mls.wasm: the client is
# built from its own directory alone, in Docker too).
#
#   rustup toolchain install 1.100.1 --profile minimal --target wasm32-wasip1
#   mls/build.sh           # build, copy
#   mls/build.sh --check   # build from nothing, compare with the committed
#                          # file, and let it and the Rust side take what the
#                          # other made (needs `pnpm --dir client install`)
#
# This code holds people's keys, so CI builds it from the source and compares
# (.github/workflows/ci.yml, "mls"). The same bytes come out wherever it is
# built, with this one compiler: another gives others, so moving it means
# building anew. Paths of the machine it was built on are taken out.
set -euo pipefail
cd "$(dirname "$0")/.."
rust=1.100.1
out=client/src/lib/mls/mls.wasm
root=$(pwd -P)
home=$(cd "${CARGO_HOME:-$HOME/.cargo}" && pwd -P)
sysroot=$(rustc "+$rust" --print sysroot)
export RUSTFLAGS="--remap-path-prefix=$home=/cargo --remap-path-prefix=$sysroot=/rust --remap-path-prefix=$root=/schatter"

build() {
  CARGO_TARGET_DIR="$1" cargo "+$rust" rustc --quiet --locked --profile wasm \
    --target wasm32-wasip1 -p schatter-mls --lib --crate-type cdylib
  built="$1/wasm32-wasip1/wasm/schatter_mls.wasm"
}

if [ "${1:-}" = "--check" ]; then
  scratch=$(mktemp -d)
  trap 'rm -rf "$scratch"' EXIT
  build "$scratch/target"
  sha256sum "$built" "$out"
  cmp "$built" "$out" || { echo "another module than the committed one: run mls/build.sh"; exit 1; }
  (cd client && node scripts/mls.check.mjs "$scratch/made.json")
  unset RUSTFLAGS
  SCHATTER_WASM_MADE="$scratch/made.json" cargo test --quiet --locked -p schatter-mls --test vectors -- \
    --ignored --exact what_the_wasm_made
  echo "the same, and both sides take what the other makes"
  exit 0
fi
build target/mls-wasm
mkdir -p "$(dirname "$out")"
install -m 644 "$built" "$out"
echo "$(wc -c < "$out") bytes, $(gzip -9c "$out" | wc -c) with gzip"
