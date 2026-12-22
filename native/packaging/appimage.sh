#!/bin/sh
# Makes the AppImage from a release build:
#   packaging/appimage.sh <appimagetool> <version> <out-dir>
# Only the program goes in; the libraries it needs (Vulkan, xkbcommon,
# ALSA, PipeWire) are the desktop's own, see README.md.
# appimagetool checks the desktop entry with `desktop-file-validate`
# (desktop-file-utils) and stops without it.
set -eu
cd "$(dirname "$0")/.."
tool=$1 version=$2 out=$3
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
mkdir -p "$dir/usr/bin"
cp target/release/schatter-native "$dir/usr/bin/"
cp packaging/linux/AppRun packaging/linux/schatter-native.desktop "$dir/"
cp ../desktop/icons/app.png "$dir/schatter-native.png"
mkdir -p "$out"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream "$dir" \
    "$out/schatter-native-$version-x86_64.AppImage"
