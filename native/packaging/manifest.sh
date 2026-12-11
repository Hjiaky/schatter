#!/bin/sh
# What an updater, or whoever takes the packages by hand, checks them
# against:
#   packaging/manifest.sh <version> <dir>
# writes into <dir>, for the schatter-native-<version>-* files there:
#
#   SHA256SUMS                       every file, as `sha256sum -c` reads it
#   schatter-native-<version>.json   {"version", "linux"?, "windows"?, "files"}
#
# `linux` and `windows` are the two packages a server lists and a running
# program replaces itself with (the AppImage, the installer), each as
# {"file", "sha256", "size"}: what a server says of them under `native` in
# /api/info, with the file's name where the server has its own address.
# `files` lists every file the same way.
set -eu
version=$1
cd "$2"
name=schatter-native-$version
rm -f SHA256SUMS "$name.json"
set -- "$name"-*
test -e "$1" || { echo "no $name-* in $PWD" >&2; exit 1; }
sha256sum -- "$@" > SHA256SUMS

entry() { printf '{"file": "%s", "sha256": "%s", "size": %s}' "$1" "$(sha256sum -- "$1" | cut -d' ' -f1)" "$(wc -c < "$1" | tr -d ' ')"; }
{
    printf '{\n  "version": "%s",\n' "$version"
    test -f "$name-x86_64.AppImage" && printf '  "linux": %s,\n' "$(entry "$name-x86_64.AppImage")"
    test -f "$name-windows-x86_64-setup.exe" && printf '  "windows": %s,\n' "$(entry "$name-windows-x86_64-setup.exe")"
    printf '  "files": [\n'
    sep=
    for file in "$@"; do
        printf '%s    %s' "$sep" "$(entry "$file")"
        sep=',
'
    done
    printf '\n  ]\n}\n'
} > "$name.json"
