#!/usr/bin/env bash
# Rune's own tests of what our copy changes (../third_party/rune/README.md,
# RUNE-CHANGES.md), on the copy in ../third_party/rune: they read files
# across Rune's whole repository, so they run in a copy of cargo's checkout
# of Rune at the pinned commit with the copy's two crates laid over it, in
# Rune's own workspace and lock. Needs that checkout (any build of native/
# fetches it) and rsync. The toolchain is the one installed (Rune names a
# newer one in rust-toolchain.toml).
#
#   ./rune-tests.sh [more cargo test arguments]
set -euo pipefail
cd "$(dirname "$0")"
rev=$(sed -n 's/^rune = { git = "[^"]*", rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
src=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/rune-*/"${rev:0:7}" | head -1)
work=${RUNE_TESTS_WORK:-${TMPDIR:-/tmp}/rune-tests}
mkdir -p "$work"
rsync -a --delete --exclude target --exclude .git "$src"/ "$work"/
rsync -a --delete --exclude target ../third_party/rune/crates/rune/ "$work"/crates/rune/
rsync -a --delete --exclude target ../third_party/rune/crates/rune-image/ "$work"/crates/rune-image/
cd "$work"
export RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-stable}
# The CPU painter (render::cpu_boot), the X11 frames (platform::cpu_frames),
# how a moving CPU window asks for its next frame (window::linux::cpu_frame),
# a later launch's hand-over to the running one (open_url::instance), dotted
# underlines (runtime::paint::content::dotted_tests) and the image atlas.
cargo test --locked -p rune --lib "$@" -- render::cpu_boot platform::cpu_frames window::linux::cpu_frame open_url::instance runtime::paint::content::dotted_tests
cargo test --locked -p rune-image --lib "$@"
# X11 frames on real servers, where Xvfb is installed: one with MIT-SHM (frames
# go through shared memory), one without it, one reached over TCP (a remote
# display: no descriptors pass), and RUNE_X11_SHM=0 (all three through the socket).
if command -v Xvfb >/dev/null; then
  x11() {
    local display=:$((150 + RANDOM % 100)) expect=$1 name status=0; shift
    Xvfb $display -screen 0 640x480x24 "$@" >/dev/null 2>&1 &
    local xvfb=$!
    sleep 1
    name=$display
    [[ " $* " == *" -listen tcp "* ]] && name=127.0.0.1$display
    DISPLAY=$name RUNE_X11_EXPECT_SHM=$expect cargo test --locked -p rune --lib -- --nocapture display_tests >x11.log 2>&1 || status=$?
    grep -E "test result|frames went|panicked" x11.log || cat x11.log
    kill $xvfb; wait $xvfb 2>/dev/null || true
    return $status
  }
  echo "X11, MIT-SHM:"; x11 1
  echo "X11, no MIT-SHM:"; x11 0 -extension MIT-SHM
  echo "X11, over TCP:"; x11 0 -listen tcp
  echo "X11, RUNE_X11_SHM=0:"; RUNE_X11_SHM=0 x11 0
fi
