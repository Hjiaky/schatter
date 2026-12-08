#!/usr/bin/env bash
# Sharing the screen under Wayland, through a real compositor and its
# portal: a headless Sway (no GPU, no X), PipeWire and WirePlumber, the real
# xdg-desktop-portal and the wlroots backend, xdg-desktop-portal-wlr.
# `wayland.sh` runs the same code against a stand-in backend, for what a
# compositor never does (it refuses, it never answers); this is what one
# does.
#
#   apt install sway xdg-desktop-portal xdg-desktop-portal-wlr pipewire \
#     wireplumber grim imagemagick dbus
#   ./wayland-share.sh build-xdpw     # once, see below
#   ./wayland-share.sh
#
# Skips, saying why, where a tool is missing. One thing needs help: the
# xdg-desktop-portal-wlr of Debian and Ubuntu (0.7.1) refuses a compositor
# that offers screen copies in memory only, as Sway does with no graphics
# card (it wants a DMA-BUF format too). `build-xdpw` builds that one program
# from the distribution's source with that one condition taken out, into
# ~/.cache/schatter-xdpw (needs deb-src sources, meson and the build
# dependencies, and root); this script uses it where it is. On a desktop with
# a graphics card the stock one does, and nothing is built.
# Ubuntu 26.04's 0.8.1 takes Sway's screen copies in memory as it is, and
# may die over a change of the screen's size (step 4 says so and goes on).
set -euo pipefail
cd "$(dirname "$0")"
cache=${XDG_CACHE_HOME:-$HOME/.cache}/schatter-xdpw

if [ "${1:-}" = build-xdpw ]; then
  mkdir -p "$cache/src"
  cd "$cache/src"
  DEBIAN_FRONTEND=noninteractive apt-get build-dep -y xdg-desktop-portal-wlr
  apt-get source xdg-desktop-portal-wlr
  cd xdg-desktop-portal-wlr-*/
  python3 - <<'PY'
p = "src/screencast/screencast.c"
s = open(p).read()
old = """	if (cast->screencopy_frame_info[WL_SHM].format == DRM_FORMAT_INVALID ||
			(cast->ctx->state->screencast_version >= 3 &&
			 cast->screencopy_frame_info[DMABUF].format == DRM_FORMAT_INVALID)) {"""
assert old in s, "the source is not the one this was written for"
open(p, "w").write(s.replace(old, "	if (cast->screencopy_frame_info[WL_SHM].format == DRM_FORMAT_INVALID) {"))
PY
  meson setup build >/dev/null
  ninja -C build
  cp build/xdg-desktop-portal-wlr "$cache/xdg-desktop-portal-wlr"
  echo "built $cache/xdg-desktop-portal-wlr"
  exit 0
fi

skip() {
  echo "SKIP wayland-share: $1"
  exit 0
}
if [ "${1:-}" != --inside ]; then
  for tool in sway swaymsg pipewire wireplumber grim convert dbus-run-session cargo; do
    command -v "$tool" >/dev/null || skip "$tool is not installed"
  done
  portal=$(ls /usr/libexec/xdg-desktop-portal /usr/lib/xdg-desktop-portal 2>/dev/null | head -n1 || true)
  [ -n "$portal" ] || skip "xdg-desktop-portal is not installed"
  xdpw=${XDPW:-}
  [ -n "$xdpw" ] || xdpw=$cache/xdg-desktop-portal-wlr
  [ -x "$xdpw" ] || xdpw=$(ls /usr/libexec/xdg-desktop-portal-wlr /usr/lib/xdg-desktop-portal-wlr 2>/dev/null | head -n1 || true)
  [ -n "$xdpw" ] || skip "xdg-desktop-portal-wlr is not installed"
  stock=0
  [ "$xdpw" = "$cache/xdg-desktop-portal-wlr" ] || stock=1
  cargo build --locked -p schatter-video --example portal_probe
  cargo test --locked --bin schatter-native --no-run
  bin=$(cargo test --locked --bin schatter-native --no-run --message-format=json 2>/dev/null |
    python3 -c '
import json, sys
for line in sys.stdin:
    m = json.loads(line)
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["target"]["name"] == "schatter-native" and m["profile"]["test"]:
        print(m["executable"])
' | tail -n1)
  work=$(mktemp -d)
  export XDG_RUNTIME_DIR=$work/run XDG_CONFIG_HOME=$work/config
  mkdir -p "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME/xdg-desktop-portal" "$XDG_CONFIG_HOME/xdg-desktop-portal-wlr"
  chmod 700 "$XDG_RUNTIME_DIR"
  # The portal is to use the wlroots backend, which is to share the one
  # screen without a dialog of its own (a person is not here).
  printf '[preferred]\ndefault=wlr\n' >"$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf"
  printf '[screencast]\nchooser_type=none\noutput_name=HEADLESS-1\n' >"$XDG_CONFIG_HOME/xdg-desktop-portal-wlr/config"
  export XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
  export WORK=$work PORTAL=$portal XDPW=$xdpw STOCK=$stock TEST_BIN=$bin
  exec dbus-run-session -- "$0" --inside
fi

# ---- inside the session's bus
probe=target/debug/examples/portal_probe
pass() { echo "PASS wayland-share: $1"; }
fail() {
  echo "FAIL wayland-share: $1"
  # How the last probe ended: a signal (SIGSEGV, SIGABRT) prints nothing of
  # its own into what was caught of it.
  [ -z "${how:-}" ] || echo "---- the last probe: $how"
  for f in sway wlr portal pipewire; do
    echo "---- $f"; tail -n 40 "$WORK/$f.log" 2>/dev/null || true
  done
  exit 1
}
# Runs the probe for at most $1 seconds with the rest as its arguments: what
# it said in $out, how it ended in $how, and its status returned.
run_probe() {
  local limit=$1 status=0
  shift
  out=$(timeout "$limit" "$probe" "$@" 2>&1) || status=$?
  case $status in
    0) how="exit 0" ;;
    124) how="still running after ${limit}s, killed (exit 124)" ;;
    *) if [ "$status" -gt 128 ]; then
         how="killed by SIG$(kill -l $((status - 128)) 2>/dev/null || echo "$((status - 128))") (exit $status)"
       else
         how="exit $status"
       fi ;;
  esac
  return "$status"
}
# Which xdg-desktop-portal-wlr, as its package says.
xdpw_version() {
  dpkg-query -W -f '${Version}' xdg-desktop-portal-wlr 2>/dev/null || echo "version unknown"
}
# The backend, started again where it has died.
start_xdpw() {
  "$XDPW" -l DEBUG >>"$WORK/wlr.log" 2>&1 &
  xdpw_pid=$!
  sleep 1
}
pipewire >"$WORK/pipewire.log" 2>&1 &
sleep 1
wireplumber >"$WORK/wireplumber.log" 2>&1 &
echo "output HEADLESS-1 mode 1280x800 bg #335577 solid_color" >"$WORK/sway.conf"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
  sway -c "$WORK/sway.conf" >"$WORK/sway.log" 2>&1 &
for _ in $(seq 50); do
  socket=$(ls "$XDG_RUNTIME_DIR" | grep -m1 '^wayland-[0-9]*$' || true)
  [ -n "$socket" ] && break
  sleep 0.2
done
[ -n "$socket" ] || fail "sway did not start"
export WAYLAND_DISPLAY=$socket SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.* | head -n1)
dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE 2>/dev/null || true
start_xdpw
"$PORTAL" -r >"$WORK/portal.log" 2>&1 &
sleep 2

# What changes on the screen is what makes a compositor send a frame (a
# still screen may send none): the background is switched now and then.
nudge() {
  while :; do
    for c in 112233 445566 778899 aabbcc; do
      sleep 0.4
      swaymsg output HEADLESS-1 bg "#$c" solid_color >/dev/null 2>&1 || true
    done
  done
}
nudge &
nudger=$!
trap 'kill $nudger 2>/dev/null || true; kill $(jobs -p) 2>/dev/null || true' EXIT

# A compositor whose portal will not share a screen held in memory only:
# said, and skipped (build-xdpw, in the head of this file).
run_probe 30 2 || true
if echo "$out" | grep -q "PROBE start failed" && grep -q "unable to receive a valid format" "$WORK/wlr.log"; then
  [ "$STOCK" = 1 ] || fail "the built portal backend refuses too: $out"
  skip "this xdg-desktop-portal-wlr wants a DMA-BUF format, which Sway has none of without a graphics card: run ./wayland-share.sh build-xdpw"
fi

# 1. The screen: its size, its colours, and a token to ask with next time.
run_probe 30 3 "$WORK/screen.ppm" "$WORK/token" || fail "the screen was not shared: $out"
echo "$out" | grep -q "PROBE size 1280x800" || fail "wrong size: $out"
echo "$out" | grep -q "PROBE token given: true" || fail "the portal gave no token: $out"
[ -s "$WORK/token" ] || fail "no token was kept"
shown=$(convert "$WORK/screen.ppm" -format '%[hex:p{300,300}]' info:)
case "$out" in *"PROBE colours"*) ;; *) fail "no colours: $out" ;; esac
echo "$out" | grep "PROBE colours" | grep -Eq "112233|445566|778899|aabbcc|335577" || fail "the screen's colours did not come: $out ($shown)"
pass "the whole screen came through the portal at 1280x800, with a token"

# 2. The next share is asked with it, and the desktop knows it.
run_probe 30 2 "" "$WORK/token" || fail "the second share failed: $out"
echo "$out" | grep -q "PROBE asking with a token: true" || fail "not asked with the token: $out"
grep -q "restore data available" "$WORK/wlr.log" || fail "the backend was not handed the choice that was kept"
pass "a second share was asked with the token, and the backend had the choice"

# 3. The pointer: asked for, and left out.
run_probe 30 1 || true
PROBE_NO_POINTER=1 run_probe 30 1 || true
grep -q "option cursor_mode:2" "$WORK/wlr.log" || fail "the pointer was not asked for"
grep -q "option cursor_mode:1" "$WORK/wlr.log" || fail "no pointer was not asked for"
pass "the pointer is asked for as embedded, and left out as hidden"

# 4. The screen changes its size while it is shared. xdg-desktop-portal-wlr
# 0.8.1 under Sway 1.11 (Ubuntu 26.04), which copies the screen through
# ext-image-copy-capture, does not always live through it: it asks Sway
# for a second frame while the first is outstanding ("session already has
# a frame object", a protocol error) and Sway drops it. Where it dies, the
# share is to end in words (it is the desktop that ended it), and the
# backend is started again for what follows.
seen=$(wc -l <"$WORK/wlr.log")
(sleep 2; swaymsg output HEADLESS-1 mode 1024x768 >/dev/null) &
run_probe 30 6 || fail "a share failed over a change of size: $out"
echo "$out" | grep -q "PROBE size 1280x800" || fail "no first size: $out"
if ! kill -0 "$xdpw_pid" 2>/dev/null ||
  [ "$(tail -n +"$((seen + 1))" "$WORK/wlr.log" | grep -c "disconnected from wayland")" != 0 ]; then
  echo "$out" | grep -q "PROBE ended: " ||
    fail "the backend died over the change of size, and the share did not end: $out"
  why=$(tail -n +"$((seen + 1))" "$WORK/wlr.log" | grep -m1 -oE "error [0-9]+: .*|disconnected from wayland" || true)
  echo "KNOWN wayland-share: xdg-desktop-portal-wlr ($(xdpw_version)) died over the change of the screen's size (${why:-no word of its own}): the share ended, in words: $(echo "$out" | grep 'PROBE ended')"
  kill "$xdpw_pid" 2>/dev/null || true
  start_xdpw
else
  echo "$out" | grep -q "PROBE size 1024x768" || fail "the new size was not followed: $out"
  echo "$out" | grep -q "PROBE ended" && fail "the share ended with the change of size: $out"
  pass "a change of the screen's size was followed (1280x800, then 1024x768)"
fi
# A backend that copies the screen as this one does may die over it at any
# change of size: the program's own share (7) leaves it out there.
resize=1
grep -q " - ext: " "$WORK/wlr.log" && resize=0
swaymsg output HEADLESS-1 mode 1280x800 >/dev/null

# 5. The compositor takes the screen away: the share ends, in words.
(sleep 2; swaymsg output HEADLESS-1 disable >/dev/null) &
began=$(date +%s)
run_probe 40 25 || true
swaymsg output HEADLESS-1 enable >/dev/null
echo "$out" | grep -q "PROBE ended: .*ended" || fail "the share did not end with its screen: $out"
[ $(($(date +%s) - began)) -lt 20 ] || fail "the share took long to end: $out"
pass "a share whose screen was taken away ended: $(echo "$out" | grep 'PROBE ended')"

# 6. No session bus, and so no portal: said at once, nothing hangs.
DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent run_probe 40 1 || true
echo "$out" | grep -q "PROBE start failed" || fail "a share without a bus: $out"
pass "without a session bus: $(echo "$out" | grep 'PROBE start failed' | cut -d: -f2-)"

# 7. The program's own share, in a call, under this compositor: its
# pictures are the screen's size, follow its changes (where the backend
# lives through them, step 4) and end with it.
how=""
SCHATTER_WAYLAND_RESIZE=$resize "$TEST_BIN" --ignored --nocapture --test-threads=1 a_share_under_wayland >"$WORK/test.log" 2>&1 ||
  { grep -v "^  \|^stack\|^note" "$WORK/test.log" | head -40; fail "the program's share"; }
followed="followed its size"
[ "$resize" = 1 ] || followed="(a change of size left out: this backend may die over it, step 4)"
pass "the program shared the screen into a call, $followed, and ended with it: $(grep -oE '(shared [0-9]+x[0-9]+|ended: .*)' "$WORK/test.log" | tr '\n' ';')"

# What was not tried is said, not left out.
echo "NOT TRIED wayland-share: sharing a window (xdg-desktop-portal-wlr offers monitors only), the portal's own dialog (a person), a GPU's DMA-BUFs (none here), GNOME's and KDE's backends"
echo "OK wayland-share"
