#!/bin/sh
# Installs or updates Leftovers for the current user on macOS and Linux:
#
#   curl -fsSL https://getleftovers.dev/install.sh | sh
#
# It downloads the release named below from GitHub, checks that it is the very
# file listed here, and puts it in one of these places:
#
#   macOS   Leftovers.app in /Applications, or in ~/Applications if you may not
#           write there
#   Linux   ~/.local/share/leftovers, with links in ~/.local/bin and an entry
#           in the applications menu
#
# It never uses sudo, and never closes a Leftovers that is open. To remove
# Leftovers again, delete what is listed above.
set -eu

# Of the latest release. After publishing one, change these and install.ps1.
version=0.1.0
macos_sha256=5ed79025c8820c6bcbdf64d3614aa871c4124bf36f7d476619fdc134dbb5d499
linux_sha256=0339fcb7ce53c9a2ab897f584b70be13be5b72b6e698bdbc0b5c16947fd1de15

repo=m-jovanovic/leftovers
page=https://github.com/$repo/releases/latest
id=tech.milanjovanovic.leftovers

say() { printf '%s\n' "$*"; }
fail() {
    printf 'Leftovers was not installed: %s\n' "$*" >&2
    exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }

clean_up() {
    [ -z "$mounted" ] || hdiutil detach -quiet "$mounted" || hdiutil detach -quiet -force "$mounted" || true
    rm -rf "$work"
    [ -z "$staged" ] || rm -rf "$staged"
}

fail_if_open() {
    # It may be in the middle of a cleanup.
    if has pgrep && pgrep -u "$(id -u)" -x leftovers-app >/dev/null; then
        fail "it is open. Choose Quit Leftovers from its icon in the tray or menu bar, then run this again."
    fi
}

# Downloads the file $1 of the release to $2, and stops if its SHA-256 is not $3.
download() {
    say "Downloading Leftovers $version"
    curl -fL --progress-bar --retry 2 -o "$2" "https://github.com/$repo/releases/download/v$version/$1" ||
        fail "the download did not finish. Try again later, or download it from $page"
    if has sha256sum; then
        actual=$(sha256sum <"$2")
    else
        actual=$(shasum -a 256 <"$2")
    fi
    [ "${actual%% *}" = "$3" ] ||
        fail "the download is not the file that was released. Nothing was changed."
}

# Puts $1 in the place of $2, and the old one back if that does not work.
replace() {
    rm -rf "$2.old"
    if [ -e "$2" ]; then
        mv "$2" "$2.old" || fail "$2 could not be replaced."
    fi
    if ! mv "$1" "$2"; then
        [ ! -e "$2.old" ] || mv "$2.old" "$2"
        fail "$2 could not be written."
    fi
    rm -rf "$2.old"
}

install_macos() {
    [ "$(sw_vers -productVersion | cut -d . -f 1)" -ge 12 ] || fail "it needs macOS 12 or newer."
    if [ -w /Applications ] && { [ ! -e "$HOME/Applications/Leftovers.app" ] || [ -e /Applications/Leftovers.app ]; }; then
        folder=/Applications
    else
        folder=$HOME/Applications
        mkdir -p "$folder"
    fi

    download "Leftovers_${version}_universal.dmg" "$work/leftovers.dmg" "$macos_sha256"
    mkdir "$work/image"
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/image" "$work/leftovers.dmg" </dev/null ||
        fail "the disk image did not open."
    mounted=$work/image
    staged=$folder/.Leftovers.app.new
    rm -rf "$staged"
    ditto "$work/image/Leftovers.app" "$staged" || fail "$folder could not be written."
    codesign --verify --deep --strict "$staged" || fail "the app in the download is damaged."

    fail_if_open
    replace "$staged" "$folder/Leftovers.app"
    say "Installed Leftovers $version in $folder."
    open "$folder/Leftovers.app" || say "Open it from there."
}

install_linux() {
    [ "$(uname -m)" = x86_64 ] ||
        fail "there is no download for $(uname -m) yet. You can build it from source: https://github.com/$repo"
    if has dpkg-query && dpkg-query -W -f '${Status}' leftovers 2>/dev/null | grep -q ' installed$'; then
        fail "the .deb package is installed already. Update it with the new .deb from $page"
    fi
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    bin=$HOME/.local/bin
    folder=$data/leftovers
    for name in leftovers leftovers-app; do
        if [ -e "$bin/$name" ] && [ ! -L "$bin/$name" ]; then
            fail "$bin/$name exists and is not from this installer."
        fi
    done

    download "Leftovers_${version}_x86_64.AppImage" "$work/leftovers.AppImage" "$linux_sha256"
    chmod +x "$work/leftovers.AppImage"
    # Unpacked, because running an AppImage as it is needs FUSE.
    (cd "$work" && ./leftovers.AppImage --appimage-extract >/dev/null </dev/null) ||
        fail "the download could not be unpacked."
    new=$work/squashfs-root
    "$new/usr/bin/leftovers" --version >/dev/null ||
        fail "it does not run on this system. It needs glibc 2.35 or newer, as in Ubuntu 22.04."
    mkdir -p "$data" "$bin" "$data/applications"
    staged=$data/.leftovers.new
    rm -rf "$staged"
    cp -R "$new/usr" "$staged" || fail "$data could not be written."
    chmod 755 "$staged"

    fail_if_open
    replace "$staged" "$folder"
    for name in leftovers leftovers-app; do
        ln -sf "$folder/bin/$name" "$bin/$name"
    done
    (cd "$folder/share/icons" && find hicolor -type f) | while read -r icon; do
        mkdir -p "$data/icons/${icon%/*}"
        cp "$folder/share/icons/$icon" "$data/icons/$icon"
    done
    {
        grep -v '^Exec=' "$folder/share/applications/$id.desktop"
        printf 'Exec="%s"\n' "$folder/bin/leftovers-app"
    } >"$data/applications/$id.desktop"

    say "Installed Leftovers $version in $folder."
    say "Open it from your applications menu, or run: $bin/leftovers-app"
    missing=$(ldd "$folder/bin/leftovers-app" | awk '/not found/ { printf " %s", $1 }')
    [ -z "$missing" ] || say "The window needs libraries that this system does not have:$missing"
}

# Called on the last line, so that half a download of this script does nothing.
main() {
    has curl || fail "it needs curl."
    mounted='' staged=''
    work=$(mktemp -d)
    trap clean_up EXIT
    trap 'exit 1' HUP INT TERM
    fail_if_open
    case $(uname -s) in
        Darwin) install_macos ;;
        Linux) install_linux ;;
        *) fail "this script is for macOS and Linux. For Windows, see $page" ;;
    esac
}

main
