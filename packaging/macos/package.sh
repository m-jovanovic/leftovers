#!/bin/sh
# Builds Leftovers.app for Apple silicon and Intel, and a disk image with it,
# into target/installers. Needs Xcode's command line tools and both targets:
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -eu
cd "$(dirname "$0")/../.."

version=$(cargo pkgid --package leftovers-app | sed 's/.*[#@]//')
out=$PWD/target/installers
work=$PWD/target/packaging
built=target
app=$work/image/Leftovers.app

# The same as LSMinimumSystemVersion in Info.plist.
export MACOSX_DEPLOYMENT_TARGET=12.0
cargo build --release --locked --workspace \
    --target aarch64-apple-darwin --target x86_64-apple-darwin

rm -rf "$work"
mkdir -p "$out" "$app/Contents/MacOS" "$app/Contents/Resources"
for name in leftovers-app leftovers; do
    lipo -create -output "$app/Contents/MacOS/$name" \
        "$built/aarch64-apple-darwin/release/$name" "$built/x86_64-apple-darwin/release/$name"
done
cp crates/app/icons/icon.icns "$app/Contents/Resources/icon.icns"
cp packaging/macos/Info.plist "$app/Contents/Info.plist"
for key in CFBundleShortVersionString CFBundleVersion; do
    plutil -replace "$key" -string "$version" "$app/Contents/Info.plist"
done

# "-" signs without a certificate. Apple silicon runs nothing unsigned, and
# joining the two halves broke the signatures that the linker made. From the
# inside out: the bundle's signature covers the tool in it.
codesign --force --sign - "$app/Contents/MacOS/leftovers"
codesign --force --sign - "$app"
codesign --verify --deep --strict --verbose=2 "$app"

ln -s /Applications "$work/image/Applications"
dmg=$out/Leftovers_${version}_universal.dmg
# Fails now and then while the system still looks at the new files.
for attempt in 1 2 3 4 5; do
    if hdiutil create -volname Leftovers -srcfolder "$work/image" -fs HFS+ -format UDZO -ov "$dmg"; then
        exit 0
    fi
    sleep $((attempt * 5))
done
exit 1
