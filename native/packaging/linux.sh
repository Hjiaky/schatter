#!/bin/sh
# Makes the Linux packages from a release build (target/release/schatter-native):
#   packaging/linux.sh <version> <out-dir> [appimagetool]
#
#   schatter-native-<version>-linux-x86_64.tar.gz   bin/ and share/ under one directory,
#                                                   to unpack anywhere or into a prefix
#   schatter-native-<version>-amd64.deb             Debian, Ubuntu
#   schatter-native-<version>-x86_64.rpm            Fedora, openSUSE (where rpmbuild is)
#   schatter-native-<version>-x86_64.AppImage       where appimagetool is given
#
# All four hold the same tree: the program, its desktop entry, the icon in
# the sizes desktops ask for, what a software centre shows, and the licence
# and the notices of the libraries in the program (packaging/notices.sh).
# Only the program goes in; the libraries it needs are the system's, and the deb
# and the rpm name them.
set -eu
cd "$(dirname "$0")/.."
version=$1 out=$2 tool=${3:-}
name=schatter-native
bin=target/release/$name
test -x "$bin" || { echo "$bin is missing: cargo build --release --locked" >&2; exit 1; }
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The day of the release, and of every file in the packages: the commit's,
# so that the same commit gives the same packages.
epoch=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}
day=$(date -u -d "@$epoch" +%Y-%m-%d)
# Debian and rpm order `0.1.0-rc.2` after 0.1.0; with a tilde, before.
pkgversion=$(echo "$version" | sed 's/-/~/')

# The tree, as it lies under a prefix.
usr=$work/tree/usr
mkdir -p "$usr/bin" "$usr/share/applications" "$usr/share/metainfo" "$usr/share/doc/$name" "$usr/share/mime/packages"
install -m 755 "$bin" "$usr/bin/$name"
install -m 644 packaging/linux/$name.desktop "$usr/share/applications/$name.desktop"
# The identity's file type, which the entry opens (`MimeType`).
install -m 644 packaging/linux/$name.mime.xml "$usr/share/mime/packages/$name.xml"
sed "s/@VERSION@/$version/; s/@DATE@/$day/" packaging/linux/$name.metainfo.xml \
    > "$usr/share/metainfo/de.schatter.native.metainfo.xml"
install -m 644 ../LICENSE "$usr/share/doc/$name/copyright"
# The notices of the libraries in the program.
sh packaging/notices.sh "$usr/share/doc/$name/THIRD-PARTY-NOTICES.txt"
chmod 644 "$usr/share/doc/$name/THIRD-PARTY-NOTICES.txt"
mark=../desktop/icons/app.png
for size in 16 24 32 48 64 128 256 512; do
    dir=$usr/share/icons/hicolor/${size}x$size/apps
    mkdir -p "$dir"
    if [ "$size" = 512 ]; then
        install -m 644 "$mark" "$dir/$name.png"
    elif command -v convert >/dev/null; then
        convert "$mark" -resize "${size}x$size" -strip "$dir/$name.png"
    else
        rmdir "$dir"
    fi
done
find "$work/tree" -exec touch -h -d "@$epoch" {} +

# What the program is linked against, which the tools find themselves,
# and below what it opens by name once it runs, which no tool can see:
# Vulkan, fonts, the keyboard, and X11 or Wayland (it needs one of the two,
# and asks for both: a desktop has them).
needed() { objdump -p "$usr/bin/$name" | awk '$1 == "NEEDED" { print $2 }'; }

# The tarball.
mkdir "$work/tar" && cp -a "$usr" "$work/tar/$name-$version"
tar -C "$work/tar" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" \
    -cf - "$name-$version" | gzip -9n > "$out/$name-$version-linux-x86_64.tar.gz"

# The deb.
if command -v dpkg-deb >/dev/null && command -v dpkg-shlibdeps >/dev/null; then
    deb=$work/deb
    mkdir -p "$deb/DEBIAN" "$work/shlibs/debian"
    cp -a "$usr" "$deb/usr"
    : > "$work/shlibs/debian/control"
    depends=$(cd "$work/shlibs" && dpkg-shlibdeps -O "$deb/usr/bin/$name" 2>/dev/null | sed 's/^shlibs:Depends=//')
    test -n "$depends"
    cat > "$deb/DEBIAN/control" <<CONTROL
Package: $name
Version: $pkgversion
Architecture: amd64
Maintainer: Schatter <noreply@schatter.invalid>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: $depends, libvulkan1, libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6
Recommends: mesa-vulkan-drivers, pipewire-pulse, pulseaudio-utils, pipewire-bin, xdg-desktop-portal
Section: net
Priority: optional
Homepage: https://github.com/hjiaky/schatter
Description: Self-hosted voice and text chat
 Schatter as a desktop program: text, voice and screen sharing with the
 people on a Schatter server. It needs a server to talk to.
CONTROL
    dpkg-deb --root-owner-group -Zxz --build "$deb" "$out/$name-$version-amd64.deb" >/dev/null
else
    echo "no dpkg-deb or dpkg-shlibdeps: no deb" >&2
fi

# The rpm. rpmbuild finds the libraries the program is linked against
# itself; the ones it opens by name are added.
if command -v rpmbuild >/dev/null; then
    cat > "$work/$name.spec" <<SPEC
Name: $name
Version: $pkgversion
Release: 1
Summary: Self-hosted voice and text chat
License: AGPL-3.0-or-later
URL: https://github.com/hjiaky/schatter
Requires: libvulkan.so.1()(64bit)
Requires: libfontconfig.so.1()(64bit)
Requires: libxkbcommon.so.0()(64bit)
Requires: libxkbcommon-x11.so.0()(64bit)
Requires: libwayland-client.so.0()(64bit)
Requires: libX11.so.6()(64bit)
Requires: libX11-xcb.so.1()(64bit)
Requires: libxcb.so.1()(64bit)
Requires: libXcursor.so.1()(64bit)
Requires: libXi.so.6()(64bit)
%global debug_package %{nil}
%global __strip /bin/true
%global __os_install_post %{nil}
%description
Schatter as a desktop program: text, voice and screen sharing with the
people on a Schatter server. It needs a server to talk to.
%install
cp -a "$usr" %{buildroot}/usr
%files
/usr/bin/$name
/usr/share/applications/$name.desktop
/usr/share/mime/packages/$name.xml
/usr/share/metainfo/de.schatter.native.metainfo.xml
/usr/share/icons/hicolor/*/apps/$name.png
%license /usr/share/doc/$name/copyright
%license /usr/share/doc/$name/THIRD-PARTY-NOTICES.txt
SPEC
    rpmbuild -bb --quiet --target x86_64 \
        --define "_topdir $work/rpm" --define "_rpmdir $work/rpm/out" \
        --define "_build_id_links none" --define "_binary_payload w19.xzdio" \
        --define "use_source_date_epoch_as_buildtime 1" --define "clamp_mtime_to_source_date_epoch 1" \
        "$work/$name.spec"
    cp "$work/rpm/out/x86_64/$name-$pkgversion-1.x86_64.rpm" "$out/$name-$version-x86_64.rpm"
else
    echo "no rpmbuild: no rpm" >&2
fi

# The AppImage: the tree, with its entry, icon and AppRun at the top,
# where the format wants them.
if [ -n "$tool" ]; then
    app=$work/AppDir
    mkdir "$app" && cp -a "$usr" "$app/usr"
    install -m 755 packaging/linux/AppRun "$app/AppRun"
    cp "$usr/share/applications/$name.desktop" "$app/$name.desktop"
    cp "$mark" "$app/$name.png"
    ln -s "$name.png" "$app/.DirIcon"
    # --no-appstream: appimagetool looks for the metainfo under the entry's
    # name only, where a validator then finds its id amiss. It is validated
    # under its own name by try-linux.sh.
    ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream "$app" \
        "$out/$name-$version-x86_64.AppImage"
else
    echo "no appimagetool given: no AppImage" >&2
fi

echo "needs: $(needed | tr '\n' ' ')"
ls -l "$out"
