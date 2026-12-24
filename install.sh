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
# It never uses sudo, and asks before it closes a Leftovers that is open. To
# remove Leftovers again, delete what is listed above.
set -eu

# Of the latest release. After publishing one, change these and install.ps1.
version=0.1.1
macos_sha256=091296a702ccc4cc5fbe416627ac15b6c960282618b47711f934b4541ed99125
linux_sha256=ba61328ac680205e822c19821a8a6e46e524d7e237ec03e43bf0a902626a5ba8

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

running() { has pgrep && pgrep -u "$(id -u)" -x leftovers-app; }

# A cleanup gets to finish: its commands are children of the app.
fail_if_cleaning() {
    for pid in $(running); do
        if ps -A -o ppid= -o args= | awk -v app="$pid" '$1 == app' |
            grep -qE 'worktree remove|branch -D|docker.* (stop|rm) '; then
            fail "it is cleaning up right now. Run this again when it is done."
        fi
    done
}

# This script itself may be coming in through stdin, so ask the terminal.
can_ask() { (: </dev/tty) 2>/dev/null; }

# Stops now if it would have to stop after the download anyway.
fail_if_stuck() {
    running >/dev/null || return 0
    fail_if_cleaning
    [ -n "$agreed" ] || can_ask ||
        fail "it is open. Choose Quit Leftovers from its icon in the tray or menu bar, then run this again."
}

# $1 is the app and $2 the command-line tool next to it.
stop_if_latest() {
    if [ -x "$1" ] && [ "$("$2" --version 2>/dev/null </dev/null)" = "leftovers $version" ]; then
        say "You already have the latest version, Leftovers $version. Nothing to do."
        exit 0
    fi
}

# Comes last, when everything is ready to take its place.
close() {
    running >/dev/null || return 0
    fail_if_stuck
    if [ -n "$agreed" ]; then
        answer=yes
    else
        printf 'Leftovers %s is ready. Close Leftovers and update now? [Y/n] ' "$version" >/dev/tty
        read -r answer </dev/tty || answer=n
    fi
    case $answer in
        '' | [Yy] | [Yy][Ee][Ss]) ;;
        *)
            say "Nothing was changed."
            exit 0
            ;;
    esac
    was_open=yes
    fail_if_cleaning
    say "Closing Leftovers"
    for pid in $(running); do
        if [ "$(uname -s)" = Darwin ]; then
            # The same as Quit in its menu.
            osascript -l JavaScript -e 'function run(pid) {
                ObjC.import("AppKit")
                $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(pid[0])).terminate
            }' "$pid" </dev/null >/dev/null 2>&1 || true
        else
            kill "$pid" 2>/dev/null || true
        fi
    done
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
        running >/dev/null || return 0
        sleep 1
    done
    fail "it did not close. Choose Quit Leftovers from its icon in the tray or menu bar, then run this again."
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

    programs=$folder/Leftovers.app/Contents/MacOS
    stop_if_latest "$programs/leftovers-app" "$programs/leftovers"
    fail_if_stuck

    download "Leftovers_${version}_universal.dmg" "$work/leftovers.dmg" "$macos_sha256"
    mkdir "$work/image"
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/image" "$work/leftovers.dmg" </dev/null ||
        fail "the disk image did not open."
    mounted=$work/image
    staged=$folder/.Leftovers.app.new
    rm -rf "$staged"
    ditto "$work/image/Leftovers.app" "$staged" || fail "$folder could not be written."
    codesign --verify --deep --strict "$staged" || fail "the app in the download is damaged."

    close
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
    stop_if_latest "$folder/bin/leftovers-app" "$folder/bin/leftovers"
    for name in leftovers leftovers-app; do
        if [ -e "$bin/$name" ] && [ ! -L "$bin/$name" ]; then
            fail "$bin/$name exists and is not from this installer."
        fi
    done

    fail_if_stuck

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

    close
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
    missing=$(ldd "$folder/bin/leftovers-app" | awk '/not found/ { printf " %s", $1 }')
    [ -z "$missing" ] || say "The window needs libraries that this system does not have:$missing"
    if [ -n "$was_open" ] && [ -z "$missing" ]; then
        nohup "$folder/bin/leftovers-app" </dev/null >/dev/null 2>&1 &
        say "It is open again."
    else
        say "Open it from your applications menu, or run: $bin/leftovers-app"
    fi
}

# Called on the last line, so that half a download of this script does nothing.
main() {
    has curl || fail "it needs curl."
    mounted='' staged='' was_open=''
    # Set by the app, when someone pressed "Update and restart" in it.
    agreed=${LEFTOVERS_UPDATE:-}
    unset LEFTOVERS_UPDATE
    work=$(mktemp -d)
    trap clean_up EXIT
    trap 'exit 1' HUP INT TERM
    case $(uname -s) in
        Darwin) install_macos ;;
        Linux) install_linux ;;
        *) fail "this script is for macOS and Linux. For Windows, see $page" ;;
    esac
}

main
