#!/usr/bin/env bash
# Rune's own tests of what the trial changed (RUNE-TRIAL.md), on the copy in
# ../third_party/rune-trial: they read files across Rune's whole repository,
# so they run in a copy of cargo's checkout of Rune at the pinned commit with
# the trial's two crates laid over it, in Rune's own workspace and lock.
# Needs that checkout (any build of native/ fetches it). The toolchain is the
# one installed (Rune names a newer one in rust-toolchain.toml).
#
#   ./rune-trial-tests.sh [more cargo test arguments]
set -euo pipefail
cd "$(dirname "$0")"
rev=$(sed -n 's/^rune = { git = "[^"]*", rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
src=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/rune-*/"${rev:0:7}" | head -1)
work=${RUNE_TRIAL_WORK:-${TMPDIR:-/tmp}/rune-trial-tests}
mkdir -p "$work"
rsync -a --delete --exclude target --exclude .git "$src"/ "$work"/
rsync -a --delete --exclude target ../third_party/rune-trial/crates/rune/ "$work"/crates/rune/
rsync -a --delete --exclude target ../third_party/rune-trial/crates/rune-image/ "$work"/crates/rune-image/
cd "$work"
export RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-stable}
# The CPU painter (render::cpu_boot), the X11 frames (platform::cpu_frames) and
# the image atlas.
cargo test --locked -p rune --lib "$@" -- render::cpu_boot platform::cpu_frames
cargo test --locked -p rune-image --lib "$@"
