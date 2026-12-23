#!/bin/sh
# Builds the installer into target/installers. Runs in Git Bash and needs
# NSIS 3 (https://nsis.sourceforge.io).
set -eu
cd "$(dirname "$0")/../.."

version=$(cargo pkgid --package leftovers-app | sed 's/.*[#@]//')
PATH="$PATH:/c/Program Files (x86)/NSIS"

# With the C runtime inside, so that nothing else has to be installed.
RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --locked --workspace

mkdir -p target/installers
makensis -V2 -WX -INPUTCHARSET UTF8 "-DVERSION=$version" \
    "-DBIN=$(cygpath --windows "$PWD/target/release")" \
    "-DOUT=$(cygpath --windows "$PWD/target/installers/Leftovers_${version}_x64-setup.exe")" \
    packaging/windows/installer.nsi
