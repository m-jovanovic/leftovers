#!/bin/sh
# Installs or updates Leftovers for the current user on macOS and Linux:
#
#   curl -fsSL https://getleftovers.dev/install.sh | sh
#
# It downloads the latest release from GitHub, checks it against the SHA-256
# that GitHub lists for it, and puts it here:
#
#   macOS   Leftovers.app in /Applications, or in ~/Applications if you may not
#           write there
#   Linux   ~/.local/share/leftovers, with links in ~/.local/bin and an entry
#           in the applications menu
#
# It never uses sudo, and never closes a Leftovers that is open. To remove
# Leftovers again, delete what is listed above.
set -eu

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

# Downloads the asset of the latest release whose name ends in $1 to $2.
download() {
    curl -fsSL --retry 2 -H "Accept: application/vnd.github+json" \
        -o "$work/release.json" "https://api.github.com/repos/$repo/releases/latest" ||
        fail "GitHub did not say what the latest release is. Try again later, or download it from $page"

    # One "key": "value" per line, whether or not GitHub indents its answer.
    # An asset's name comes before its digest and address.
    # shellcheck disable=SC2046 # Neither of the two holds spaces.
    set -- "$1" "$2" $(tr '{' ',' <"$work/release.json" | tr ',' '\n' | awk -F '"' -v end="$1" '
        $2 == "name" { found = substr($4, length($4) - length(end) + 1) == end }
        found && $2 == "digest" { digest = $4 }
        found && $2 == "browser_download_url" { print digest, $4; exit }')
    [ $# -eq 4 ] || fail "the latest release has no checked download for this system. See $page"
    expected=${3#sha256:}
    case $4 in
        "https://github.com/$repo/releases/download/"*) ;;
        *) fail "GitHub named an unexpected address: $4" ;;
    esac

    say "Downloading ${4##*/}"
    curl -fL --progress-bar --retry 2 -o "$2" "$4" || fail "the download did not finish."
    if has sha256sum; then
        actual=$(sha256sum <"$2")
    else
        actual=$(shasum -a 256 <"$2")
    fi
    [ "${actual%% *}" = "$expected" ] ||
        fail "the download is not the file that GitHub lists. Nothing was changed."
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

    download _universal.dmg "$work/leftovers.dmg"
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
    say "Installed Leftovers in $folder."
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

    download _x86_64.AppImage "$work/leftovers.AppImage"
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

    say "Installed Leftovers in $folder."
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
