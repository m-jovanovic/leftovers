#!/bin/sh
# Builds the .deb and the AppImage into target/installers. Needs dpkg-dev.
# The result runs on this system's version of glibc and newer ones.
set -eu
cd "$(dirname "$0")/../.."

id=tech.milanjovanovic.leftovers
version=$(cargo pkgid --package leftovers-app | sed 's/.*[#@]//')
arch=$(dpkg --print-architecture)
out=$PWD/target/installers
work=$PWD/target/packaging
bin=target/release
icons=crates/app/icons

cargo build --release --locked --workspace
rm -rf "$work"
mkdir -p "$work" "$out"

# Everything both packages contain, below the folder given.
install_files() {
    install -Dm755 -t "$1/usr/bin" "$bin/leftovers-app" "$bin/leftovers"
    install -Dm644 "packaging/linux/$id.desktop" "$1/usr/share/applications/$id.desktop"
    hicolor=$1/usr/share/icons/hicolor
    install -Dm644 "$icons/32x32.png" "$hicolor/32x32/apps/$id.png"
    install -Dm644 "$icons/128x128.png" "$hicolor/128x128/apps/$id.png"
    install -Dm644 "$icons/128x128@2x.png" "$hicolor/256x256/apps/$id.png"
    install -Dm644 "$icons/icon.svg" "$hicolor/scalable/apps/$id.svg"
    install -Dm644 LICENSE "$1/usr/share/doc/leftovers/copyright"
}

# --- .deb ---

deb=$work/deb
install_files "$deb"

# The tool insists on a source package around it.
mkdir -p "$work/source/debian"
touch "$work/source/debian/control"
linked=$(cd "$work/source" && dpkg-shlibdeps -O --ignore-missing-info \
    "$deb/usr/bin/leftovers-app" "$deb/usr/bin/leftovers" | sed 's/^shlibs:Depends=//')

mkdir -p "$deb/DEBIAN"
# The libraries after $linked are opened while running, for Vulkan or OpenGL
# and for Wayland.
cat > "$deb/DEBIAN/control" <<CONTROL
Package: leftovers
Version: $version
Architecture: $arch
Maintainer: Milan Jovanović <m-jovanovic@users.noreply.github.com>
Installed-Size: $(du --summarize --block-size=1K "$deb/usr" | cut -f1)
Depends: $linked, libvulkan1, libegl1, libwayland-client0, libwayland-egl1
Recommends: git, mesa-vulkan-drivers
Section: devel
Priority: optional
Homepage: https://github.com/m-jovanovic/leftovers
Description: Shows what coding agents leave behind
 A tray app that lists the git worktrees, dev servers and containers that
 coding agents such as Claude Code, Codex and Cursor left on this computer.
CONTROL
dpkg-deb --build --root-owner-group "$deb" "$out/leftovers_${version}_$arch.deb"

# --- AppImage ---

if [ "$(uname -m)" != x86_64 ]; then
    echo "The AppImage is only built on x86_64." >&2
    exit
fi

# Downloads $2 to $1, and stops if it is not the file we know.
fetch() {
    [ -f "$1" ] || curl --fail --silent --show-error --location --output "$1" "$2"
    echo "$3  $1" | sha256sum --check --quiet
}
tools=$PWD/target/packaging-tools
mkdir -p "$tools"
fetch "$tools/appimagetool" \
    https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
fetch "$tools/runtime" \
    https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
chmod +x "$tools/appimagetool"

appdir=$work/Leftovers.AppDir
install_files "$appdir"
ln -s usr/bin/leftovers-app "$appdir/AppRun"
ln -s "usr/share/applications/$id.desktop" "$appdir/$id.desktop"
ln -s "usr/share/icons/hicolor/256x256/apps/$id.png" "$appdir/$id.png"
ln -s "$id.png" "$appdir/.DirIcon"
# Unpacks itself instead of mounting, because build machines often lack FUSE.
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tools/appimagetool" --no-appstream \
    --runtime-file "$tools/runtime" "$appdir" "$out/Leftovers_${version}_x86_64.AppImage"
