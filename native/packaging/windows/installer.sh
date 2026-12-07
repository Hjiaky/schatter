#!/bin/sh
# Makes the Windows installer:
#   packaging/windows/installer.sh <makensis> <version> <schatter-native.exe> <installer.exe>
# On Windows (Git's shell) and, for trying the script, on Linux.
set -eu
nsis=$1 version=$2 bin=$3 out=$4
here=$(cd "$(dirname "$0")" && pwd)
# The script is UTF-8 (its German line), which makensis must be told.
# The version as Windows wants it in a file's properties: four numbers.
numbers=$(echo "$version" | sed 's/-.*//').0
echo "$numbers" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+\.0$' || { echo "not a version: $version" >&2; exit 1; }
script=$here/schatter.nsi
if command -v cygpath >/dev/null; then
    bin=$(cygpath -w "$bin") out=$(cygpath -w "$out") script=$(cygpath -w "$script")
fi
"$nsis" -V2 -INPUTCHARSET UTF8 -DVERSION="$version" -DNUMBERS="$numbers" -DBIN="$bin" -DOUT="$out" "$script"
