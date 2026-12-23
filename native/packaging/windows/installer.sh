#!/bin/sh
# Makes the Windows installer:
#   packaging/windows/installer.sh <makensis> <version> <schatter-native.exe> <installer.exe>
# On Windows (Git's shell) and, for trying the script, on Linux. The notices of
# the libraries (packaging/notices.sh) are made for it, and go into it beside the
# program; NOTICES=<file> takes one that is made already.
set -eu
nsis=$1 version=$2 bin=$3 out=$4
here=$(cd "$(dirname "$0")" && pwd)
# The script is UTF-8 (its German line), which makensis must be told.
# The version as Windows wants it in a file's properties: four numbers.
numbers=$(echo "$version" | sed 's/-.*//').0
echo "$numbers" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+\.0$' || { echo "not a version: $version" >&2; exit 1; }
script=$here/schatter.nsi
notices=${NOTICES:-}
if [ -z "$notices" ]; then
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    notices=$work/THIRD-PARTY-NOTICES.txt
    sh "$here/../notices.sh" "$notices"
fi
if command -v cygpath >/dev/null; then
    bin=$(cygpath -w "$bin") out=$(cygpath -w "$out") script=$(cygpath -w "$script") notices=$(cygpath -w "$notices")
fi
"$nsis" -V2 -INPUTCHARSET UTF8 -DVERSION="$version" -DNUMBERS="$numbers" -DBIN="$bin" -DNOTICES="$notices" -DOUT="$out" "$script"
