#!/usr/bin/env bash
# What an APK has to be before anyone installs it: for each one named, that
# its libraries load on phones with pages of 16 kB, that shrinking left what
# is reached by name (the door to the Rust core, the readers of its JSON),
# who signed it, and how large it is. Needs ANDROID_HOME, and the mapping R8
# wrote beside the build.
#
#   release/check.sh app/build/outputs/apk/release/*.apk
#
# KEY_SHA256, where it is set, is the certificate each has to be signed with.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
tools=$(find "${ANDROID_HOME:?}/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -1)
readelf=$(find "$ANDROID_HOME/ndk" -name llvm-readelf | sort -V | tail -1)
mapping=$here/app/build/outputs/mapping/release/mapping.txt
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

wrong() { echo "::error::$1"; exit 1; }
test $# -gt 0 || wrong "no APK was named"

grep -rl Serializable "$here/app/src/main/kotlin" | sort | while read -r file; do
  awk '/^package / { package = $2 }
    /@(kotlinx\.serialization\.)?Serializable/ { on = 1 }
    on && match($0, /class [A-Za-z]+/) { if ($0 !~ /enum class/) print package "." substr($0, RSTART + 6, RLENGTH - 6); on = 0 }' "$file"
done > "$work/types.txt"
test -s "$work/types.txt" || wrong "no type is read from JSON"

for apk in "$@"; do
  name=$(basename "$apk")
  rm -rf "$work/apk" && mkdir "$work/apk"
  unzip -q "$apk" -d "$work/apk"

  # 16 kB: in the APK, where a library is read from without being unpacked,
  # and in the library, whose parts are laid out for the largest page.
  "$tools/zipalign" -c -P 16 4 "$apk" || wrong "$name: not aligned to 16 kB"
  libs=$(find "$work/apk/lib" -name '*.so')
  grep -q libschatter_android.so <<<"$libs" || wrong "$name: no Rust core in it"
  for lib in $libs; do
    # Phones of 32 bits have pages of 4 kB.
    case $lib in */armeabi-v7a/*) continue ;; esac
    while read -r align; do
      test $((align)) -ge 16384 || wrong "$name: $(basename "$lib") is laid out for pages of $align"
    done < <("$readelf" -lW "$lib" | awk '$1 == "LOAD" { print $NF }')
  done

  # Each function `Native.kt` declares is there under its name, and the
  # library has it.
  "$tools/dexdump" "$work"/apk/classes*.dex > "$work/dex.txt"
  awk "/Class descriptor/ { on = /'Lde\/schatter\/android\/core\/Native;'/ } on && /^      name / { gsub(/'/, \"\"); print \$3 }" \
    "$work/dex.txt" | sort -u > "$work/kept.txt"
  core=$(grep libschatter_android.so <<<"$libs")
  "$readelf" --dyn-syms -W "$core" | grep -o 'Java_de_schatter_android_core_Native_[a-zA-Z0-9]*' | sort -u > "$work/exported.txt"
  for f in $(sed -n 's/.*external fun \([a-zA-Z0-9]*\)(.*/\1/p' "$here/app/src/main/kotlin/de/schatter/android/core/Native.kt"); do
    grep -qx "$f" "$work/kept.txt" || wrong "$name: Native.$f was shrunk away"
    grep -qx "Java_de_schatter_android_core_Native_$f" "$work/exported.txt" || wrong "$name: the core has no $f"
  done

  # A reader for each type the app reads JSON into, wherever it stands. They
  # are renamed; the mapping says that they are there. (An enum has none.)
  while read -r type; do
    grep -qE "^${type%.*}\\.([A-Za-z]+\\\$)*${type##*.}\\\$\\\$serializer -> " "$mapping" || wrong "$type: its serializer was shrunk away"
  done < "$work/types.txt"

  cert=$("$tools/apksigner" verify --print-certs "$apk" | sed -n 's/.*certificate SHA-256 digest: //p' | head -1)
  test -n "$cert" || wrong "$name: not signed"
  if test -n "${KEY_SHA256:-}" && test "$cert" != "$(tr -d ':' <<<"$KEY_SHA256" | tr 'A-F' 'a-f')"; then
    wrong "$name: signed with $cert"
  fi
  printf '%s\t%s bytes\tcore %s bytes\tdex %s bytes\tkey %s\n' "$name" "$(stat -c %s "$apk")" "$(stat -c %s "$core")" \
    "$(cat "$work"/apk/classes*.dex | wc -c)" "${cert:0:16}"
done
