#!/bin/bash
# Tries the Linux packages packaging/linux.sh made:
#   packaging/try-linux.sh <dir with the packages> [dir for screenshots]
# Each is unpacked into a root of its own (never into this system), looked
# through (the entry, the icons, the metainfo, the notices, what it says it
# needs), and its program started on a virtual display with a home of its
# own until its window is there.
#
#   apt install xvfb openbox xdotool imagemagick mesa-vulkan-drivers \
#     desktop-file-utils appstream rpm cpio
set -euo pipefail
dir=$(cd "$1" && pwd)
shots=${2:-}
name=schatter-native
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
say() { echo "== $*"; }
bad() { echo "FAILED: $*"; failed=1; }

# The tree every package holds, under <root>/<prefix>.
look() {
    local usr=$1 what=$2
    test -x "$usr/bin/$name" || bad "$what: no program"
    desktop-file-validate "$usr/share/applications/$name.desktop" || bad "$what: the desktop entry"
    appstreamcli validate --no-net "$usr/share/metainfo/de.schatter.native.metainfo.xml" >"$work/appstream" 2>&1 ||
        { cat "$work/appstream"; bad "$what: the metainfo"; }
    for size in 16 32 48 128 256 512; do
        test "$(identify -format '%wx%h' "$usr/share/icons/hicolor/${size}x$size/apps/$name.png")" = "${size}x$size" ||
            bad "$what: the icon of $size"
    done
    "$usr/bin/$name" --version | grep -q "^$name " || bad "$what: --version"
    # The licence, and the notices of the libraries in the program: there,
    # and naming the codecs and the licences that ask for a notice.
    test -s "$usr/share/doc/$name/copyright" || bad "$what: no copyright file"
    local notices=$usr/share/doc/$name/THIRD-PARTY-NOTICES.txt
    test -s "$notices" || bad "$what: no THIRD-PARTY-NOTICES.txt"
    for word in fabric_av1 fabric_vp9 openh264 'Alliance for Open Media' 'Mozilla Public License'; do
        grep -qF "$word" "$notices" 2>/dev/null || bad "$what: the notices do not name $word"
    done
}

# Starts a program and waits for its window. A home of its own: nothing
# of this user's is read or written, and a desktop entry the program
# writes for itself is seen.
start() {
    local what=$1 written=$2
    shift 2
    local home=$work/home-$what
    mkdir -p "$home"
    say "$what: starting"
    if env -u CI HOME=$home XDG_DATA_HOME=$home/.local/share XDG_CONFIG_HOME=$home/.config \
        SCHATTER_AUDIO=null SHOT="${shots:+$shots/$what.png}" \
        xvfb-run -a -s "-screen 0 1280x720x24" bash -c '
            openbox >/dev/null 2>&1 &
            "$@" >"$HOME/out" 2>&1 &
            pid=$!
            for _ in $(seq 60); do
                id=$(xdotool search --class schatter-native 2>/dev/null | head -1) && test -n "$id" && break
                kill -0 $pid 2>/dev/null || break
                sleep 0.5
            done
            test -n "${id:-}" || { echo "no window"; cat "$HOME/out"; kill $pid 2>/dev/null; exit 1; }
            sleep 3
            kill -0 $pid || { echo "the program ended"; cat "$HOME/out"; exit 1; }
            xdotool getwindowname "$id"
            test -z "$SHOT" || import -window root "$SHOT"
            kill $pid
        ' start "$@"; then
        say "$what: its window came up"
    else
        bad "$what: no window"
    fi
    # Only a program no package's entry speaks for writes one of its own.
    local entry=$home/.local/share/applications/$name.desktop
    if [ "$written" = writes ]; then
        test -f "$entry" || bad "$what: wrote no desktop entry"
    else
        test ! -e "$entry" || bad "$what: wrote a desktop entry beside the package's"
    fi
}

test -z "$shots" || mkdir -p "$shots"

for file in "$dir"/$name-*-linux-x86_64.tar.gz; do
    say "$(basename "$file")"
    # As it is unpacked: anywhere, where no desktop looks.
    mkdir "$work/tar" && tar -C "$work/tar" -xzf "$file"
    top=$(ls "$work/tar")
    look "$work/tar/$top" tarball
    start tarball writes "$work/tar/$top/bin/$name"
    # And into a prefix desktops read.
    mkdir -p "$work/prefix" && tar -C "$work/prefix" --strip-components=1 -xzf "$file"
    XDG_DATA_DIRS=$work/prefix/share:/usr/share start tarball-prefix leaves "$work/prefix/bin/$name"
done

for file in "$dir"/$name-*-amd64.deb; do
    say "$(basename "$file")"
    dpkg-deb --info "$file" | sed -n 's/^ \(Package\|Version\|Depends\|Recommends\):/  &/p'
    mkdir "$work/deb" && dpkg-deb -x "$file" "$work/deb"
    look "$work/deb/usr" deb
    # Every library it names is one this system knows by that name.
    for dep in $(dpkg-deb -f "$file" Depends | sed 's/([^)]*)//g; s/,/ /g'); do
        apt-cache show "$dep" >/dev/null 2>&1 || bad "deb: depends on $dep, which is no package here"
    done
    XDG_DATA_DIRS=$work/deb/usr/share:/usr/share start deb leaves "$work/deb/usr/bin/$name"
done

for file in "$dir"/$name-*-x86_64.rpm; do
    say "$(basename "$file")"
    rpm -qp --queryformat '  %{NAME} %{VERSION}-%{RELEASE} %{ARCH}\n' "$file"
    rpm -qpR "$file" | grep '^lib.*()(64bit)$' | sed 's/()(64bit)//' | tr '\n' ' ' | sed 's/^/  needs /'; echo
    rpm -qpR "$file" | grep -q '^libvulkan.so.1' || bad "rpm: does not ask for Vulkan"
    mkdir "$work/rpm" && (cd "$work/rpm" && rpm2cpio "$file" | cpio -idm --quiet)
    look "$work/rpm/usr" rpm
    XDG_DATA_DIRS=$work/rpm/usr/share:/usr/share start rpm leaves "$work/rpm/usr/bin/$name"
done

for file in "$dir"/$name-*-x86_64.AppImage; do
    say "$(basename "$file")"
    # Extracted rather than mounted: a container has no FUSE.
    (cd "$work" && "$file" --appimage-extract >/dev/null)
    look "$work/squashfs-root/usr" AppImage
    test -f "$work/squashfs-root/$name.desktop" && test -e "$work/squashfs-root/.DirIcon" || bad "AppImage: no entry or icon at its top"
    APPIMAGE=$file start AppImage writes "$work/squashfs-root/AppRun"
    grep -qF "Exec=\"$file\"" "$work/home-AppImage/.local/share/applications/$name.desktop" || bad "AppImage: its entry does not start the image"
done

test $failed = 0 && say "all packages tried"
exit $failed
