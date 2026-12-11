#!/usr/bin/env bash
# The Windows build in use, under Wine (tests/wine.rs): a name typed in, a
# local server, messages both ways, a file attached through Wine's Open
# dialog and one saved through its Save dialog, the settings and the
# microphone tested there, a call with the Linux build through WASAPI in a
# PipeWire room, the screen shared with GDI and the Linux build's screen
# watched, a game of pool, the window closed to the tray and shown from
# it, a second start; then the installed program updating itself from a
# local HTTPS server with the real installer (`/S --updated`).
#
#   apt install mingw-w64 wine wine64 xvfb openbox stalonetray xdotool \
#     imagemagick dbus pipewire pipewire-pulse wireplumber pulseaudio-utils \
#     nsis openssl
#   dpkg --add-architecture i386 && apt update && apt install wine32:i386
#   rustup target add x86_64-pc-windows-gnu
#   ./windows-use.sh [dir for screenshots]
#
# Everything it starts (displays, window manager, tray, sound server,
# Wine) ends with it.
set -euo pipefail
cd "$(dirname "$0")"
target=x86_64-pc-windows-gnu

if [ "${1:-}" != --inside ]; then
  if [ -n "${1:-}" ]; then
    mkdir -p "$1"
    export WINE_SHOTS=$(cd "$1" && pwd)
  fi
  cargo build --locked --target $target --bin schatter-native
  cargo build --locked --bin schatter-native
  cargo test --locked --test wine --no-run
  # A bus of its own for the sound server; the rest runs inside it.
  exec dbus-run-session -- "$0" --inside
fi

work=$PWD/target/$target/wine/use
rm -rf "$work"
mkdir -p "$work"
export WINE_SCRATCH=$work
export WINEDEBUG=-all
# Wine passes the environment on to Windows programs: a bundle of this
# machine's named in SSL_CERT_FILE would be read by rustls-native-certs in
# place of Windows' own store.
unset SSL_CERT_FILE SSL_CERT_DIR WINEPATH
# Wine 9 crashes making its server's directory when there is no
# /run/user/<uid> (a container); give it one.
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
export XDG_CONFIG_HOME=$work/config
mkdir -p "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d"
: > "$XDG_CONFIG_HOME/wireplumber/bluetooth.lua.d/90-enable-all.lua"

prefixes=()
cleanup() {
  for p in "${prefixes[@]}"; do WINEPREFIX=$p wineserver -k 2>/dev/null || true; done
  kill $(jobs -p) 2>/dev/null || true
  wait 2>/dev/null || true
}
trap cleanup EXIT

# A Wine directory, made without the mingw libraries in WINEPATH (with
# them, its 32-bit half loads mingw's 64-bit zlib1.dll and nothing starts
# afterwards); they go into its 64-bit system32 instead, with the stand-in
# for icuuc.dll that Windows 10 has and Wine has not, so that 32-bit
# programs (the installer) start too.
make_prefix() {
  local p=$1
  prefixes+=("$p")
  WINEPREFIX=$p wine wineboot --init >/dev/null 2>&1 || true
  # Its server and desktop stay a moment after, made without a display:
  # a program started then joins that desktop, which has no driver, and
  # no window opens ("Call not implemented"). They go first.
  WINEPREFIX=$p wineserver -w 2>/dev/null || true
  local sys=$p/drive_c/windows/system32
  test -f "$sys/kernel32.dll" &&
  x86_64-w64-mingw32-gcc -shared -O2 -o "$sys/icuuc.dll" packaging/wine/icuuc.c &&
  cp "$(ls -d /usr/lib/gcc/x86_64-w64-mingw32/*-posix | head -1)"/{libstdc++-6.dll,libgcc_s_seh-1.dll} \
    /usr/x86_64-w64-mingw32/lib/libwinpthread-1.dll "$sys/"
}

# A display with a window manager, named in the variable $1.
display() {
  local fifo=$work/display-$1 n
  mkfifo "$fifo"
  Xvfb -displayfd 3 -screen 0 1600x1000x24 3>"$fifo" >/dev/null 2>&1 &
  read -r n <"$fifo"
  DISPLAY=:$n openbox >/dev/null 2>&1 &
  export "$1=:$n"
}

display WINE_DISPLAY
display WINE_LINUX_DISPLAY
# A tray (XEmbed) for Wine to put the program's icon in.
DISPLAY=$WINE_DISPLAY stalonetray --geometry 4x1+1200+940 -i 24 >/dev/null 2>&1 &

# The room: speakers that play into the microphone.
pipewire >/dev/null 2>&1 &
sleep 1
pipewire-pulse >/dev/null 2>&1 &
wireplumber >/dev/null 2>&1 &
sleep 2
pactl load-module module-null-sink sink_name=room >/dev/null
pactl set-default-sink room
pactl set-default-source room.monitor

failed=0
run() { echo "== $*"; "$@" || failed=1; }
tests=$(cargo test --locked --test wine --no-run --message-format=json 2>/dev/null |
  python3 -c '
import json, sys
for line in sys.stdin:
    m = json.loads(line)
    if m.get("reason") == "compiler-artifact" and m["target"]["name"] == "wine" and m.get("executable"):
        print(m["executable"])')

export WINEPREFIX=$work/prefix
make_prefix "$WINEPREFIX"
export WINE_PROGRAM=$PWD/target/$target/debug/schatter-native.exe
export WINE_DOWNLOADS=$WINEPREFIX/drive_c/users/$(id -un)/Downloads
# What tells Wine's shortcoming in one instance from a fault of the program.
export WINE_PIPE_PROBE=$work/first-pipe.exe
x86_64-w64-mingw32-gcc -O2 -o "$WINE_PIPE_PROBE" packaging/wine/first-pipe.c
run "$tests" --ignored --nocapture --exact the_windows_build_in_use
wineserver -k 2>/dev/null || true

# The update. A copy of the program without its debug information (a
# fifth of the size) goes into two installers: 0.1.0, installed, and
# 9.9.9, which the server offers.
update() {
  local exe=$work/schatter-native.exe older newer
  x86_64-w64-mingw32-strip -o "$exe" "$WINE_PROGRAM" || return 1
  sh packaging/windows/installer.sh makensis 0.1.0 "$exe" "$work/setup-0.1.0.exe" >/dev/null &
  older=$!
  sh packaging/windows/installer.sh makensis 9.9.9 "$exe" "$work/setup-9.9.9.exe" >/dev/null &
  newer=$!
  wait $older && wait $newer || return 1
  # The server's certificate, from an authority that only this Wine
  # directory trusts: in the user's root store in its registry, where
  # Windows keeps one a person added.
  (
    set -e
    cd "$work"
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout ca.key \
      -out ca.pem -days 1 -subj /CN=schatter-wine-test -addext basicConstraints=critical,CA:TRUE \
      -addext keyUsage=critical,keyCertSign 2>/dev/null
    openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout tls.key -out tls.csr \
      -subj /CN=localhost 2>/dev/null
    printf 'subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\n' >tls.ext
    openssl x509 -req -in tls.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out tls.pem -days 1 \
      -extfile tls.ext 2>/dev/null
    openssl x509 -in ca.pem -outform der -out ca.der
  ) || return 1
  export WINEPREFIX=$work/installed
  make_prefix "$WINEPREFIX" || return 1
  python3 - "$work/ca.der" >"$work/ca.reg" <<'EOF'
import hashlib, struct, sys
der = open(sys.argv[1], "rb").read()
# The registry's form of a certificate: its properties, here the one that
# holds the certificate itself (CERT_CERT_PROP_ID).
blob = struct.pack("<III", 32, 1, len(der)) + der
print("Windows Registry Editor Version 5.00\n")
print("[HKEY_CURRENT_USER\\Software\\Microsoft\\SystemCertificates\\Root\\Certificates\\%s]"
      % hashlib.sha1(der).hexdigest().upper())
print('"Blob"=hex:' + ",".join("%02x" % b for b in blob))
EOF
  wine regedit /S "$(winepath -w "$work/ca.reg")" || return 1
  # As after wineboot: what regedit started without a display goes first,
  # and what the installer started, before the program is.
  wineserver -w 2>/dev/null || true
  DISPLAY=$WINE_DISPLAY timeout 180 wine "$work/setup-0.1.0.exe" /S || return 1
  wineserver -w 2>/dev/null || true
  export WINE_INSTALLED="$WINEPREFIX/drive_c/users/$(id -un)/AppData/Local/Programs/Schatter Native/schatter-native.exe"
  test -f "$WINE_INSTALLED" || return 1
  export WINE_SETUP_NEWER=$work/setup-9.9.9.exe WINE_TLS_CERT=$work/tls.pem WINE_TLS_KEY=$work/tls.key
  "$tests" --ignored --nocapture --exact an_update_through_the_installer
}
if command -v makensis >/dev/null && [ -e /usr/lib/i386-linux-gnu/wine ]; then
  run update
else
  echo "SKIPPED: the update (needs nsis and wine32)"
fi
exit $failed
