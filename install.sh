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
#   Linux   ~/.local/share/leftovers, with an entry in the applications menu
#
# On both, ~/.local/bin gets a link for the command "leftovers". If that folder
# is not on your PATH, one line at the end of ~/.zshrc, ~/.bashrc or
# ~/.bash_profile puts it there.
#
# It never uses sudo, and asks before it closes a Leftovers that is open. This
# takes away all of the above again, and leaves your settings:
#
#   curl -fsSL https://getleftovers.dev/install.sh | sh -s uninstall
set -eu

# Of the latest release. After publishing one, change these and install.ps1.
version=0.1.10
macos_sha256=c0b897c2725bfb97cb07c607062199650cde1e55d43317320cc928075562efe8
linux_sha256=d8b9c6269e01e98ef75b01cb8c1ff8b2dc923d995fafe2548f4a02fe74f0cc1c

repo=m-jovanovic/leftovers
page=https://github.com/$repo/releases/latest
id=tech.milanjovanovic.leftovers

say() { printf '%s\n' "$*"; }
fail() {
    printf 'Leftovers was not %s: %s\n' "${doing:-installed}" "$*" >&2
    exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }

clean_up() {
    [ -z "$mounted" ] || hdiutil detach -quiet "$mounted" || hdiutil detach -quiet -force "$mounted" || true
    rm -rf "$work"
    [ -z "$staged" ] || rm -rf "$staged"
}

running() {
    has pgrep || return 1
    if [ "$(uname -s)" = Darwin ]; then
        # Without -a it leaves out the app when the app started this script.
        pgrep -a -u "$(id -u)" -x leftovers-app
    else
        pgrep -u "$(id -u)" -x leftovers-app
    fi
}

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
is_latest() { [ -x "$1" ] && [ "$("$2" --version 2>/dev/null </dev/null)" = "leftovers $version" ]; }

stop_if_latest() {
    if is_latest "$1" "$2"; then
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
        printf '%s ' "$question" >/dev/tty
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
    # Up to 15 seconds.
    waited=0
    while [ "$waited" -lt 150 ]; do
        running >/dev/null || return 0
        sleep 0.1
        waited=$((waited + 1))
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

# The end of the line that puts ~/.local/bin on PATH, to find it again.
mark='# Added by Leftovers'

# The file that new terminals read, for the shells whose way of writing it is
# known. Nothing for others.
profile() {
    case ${SHELL##*/} in
        zsh) printf '%s\n' "${ZDOTDIR:-$HOME}/.zshrc" ;;
        bash) if [ "$(uname -s)" = Darwin ]; then
            printf '%s\n' "$HOME/.bash_profile"
        else
            printf '%s\n' "$HOME/.bashrc"
        fi ;;
    esac
}

# Links each program named after $1, a folder, and makes sure that a terminal
# finds them. Never replaces a file that is not a link.
link() {
    from=$1
    shift
    mkdir -p "$bin"
    for name in "$@"; do
        if [ -e "$bin/$name" ] && [ ! -L "$bin/$name" ]; then
            say "$bin/$name is not from this installer, so it stays as it is."
        else
            ln -sf "$from/$name" "$bin/$name"
        fi
    done
    case :$PATH: in
        *":$bin:"*)
            say "In a terminal, type: leftovers --help"
            return 0
            ;;
    esac
    # The person pressed a button for a new version, not for a change to a file
    # of theirs.
    [ -z "$agreed" ] || return 0
    profile=$(profile)
    if [ -z "$profile" ]; then
        say "For the command leftovers, put $bin on your PATH."
        return 0
    fi
    # Started from the app, PATH is not the one that terminals have.
    if ! grep -qs '\.local/bin' "$profile"; then
        # On a line of its own, whatever the file ends in.
        if [ -s "$profile" ] && [ -n "$(tail -c 1 "$profile")" ]; then
            echo >>"$profile"
        fi
        # shellcheck disable=SC2016 # For that shell to fill in.
        printf 'export PATH="$HOME/.local/bin:$PATH" %s\n' "$mark" >>"$profile" || {
            say "For the command leftovers, put $bin on your PATH."
            return 0
        }
        say "Added $bin to your PATH in $profile."
    fi
    say "In a new terminal, type: leftovers --help"
}

unlink_all() {
    for name in leftovers leftovers-app; do
        case $(readlink "$bin/$name" 2>/dev/null) in
            */Leftovers.app/Contents/MacOS/"$name" | */leftovers/bin/"$name") rm -f "$bin/$name" ;;
        esac
    done
    profile=$(profile)
    if [ -n "$profile" ] && grep -qsF "$mark" "$profile"; then
        # Written back into the same file, which may be a link itself.
        grep -vF "$mark" "$profile" >"$work/profile" || true
        cat "$work/profile" >"$profile"
    fi
}

uninstall() {
    doing=removed
    question="Close Leftovers and remove it? [Y/n]"
    close
    unlink_all
    if [ "$(uname -s)" = Darwin ]; then
        rm -rf /Applications/Leftovers.app "$HOME/Applications/Leftovers.app"
        rm -rf "$HOME/Library/Caches/$id"
    else
        rm -rf "$data/leftovers" "$data/applications/$id.desktop"
        for icon in "$data"/icons/hicolor/*/apps/"$id".*; do
            rm -f "$icon"
        done
        rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/$id"
    fi
    say "Leftovers is gone. Your settings are still there, in case you come back."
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
    # The app only asks for a version newer than its own. So an earlier try did
    # install this one, but the old one is still open.
    if [ -n "$agreed" ] && running >/dev/null && is_latest "$programs/leftovers-app" "$programs/leftovers"; then
        close
        open "$folder/Leftovers.app"
        return
    fi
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
    link "$programs" leftovers
    open "$folder/Leftovers.app" || say "Open it from there."
}

install_linux() {
    [ "$(uname -m)" = x86_64 ] ||
        fail "there is no download for $(uname -m) yet. You can build it from source: https://github.com/$repo"
    if has dpkg-query && dpkg-query -W -f '${Status}' leftovers 2>/dev/null | grep -q ' installed$'; then
        fail "the .deb package is installed already. Update it with the new .deb from $page"
    fi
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
    mkdir -p "$data" "$data/applications"
    staged=$data/.leftovers.new
    rm -rf "$staged"
    cp -R "$new/usr" "$staged" || fail "$data could not be written."
    chmod 755 "$staged"

    close
    replace "$staged" "$folder"
    (cd "$folder/share/icons" && find hicolor -type f) | while read -r icon; do
        mkdir -p "$data/icons/${icon%/*}"
        cp "$folder/share/icons/$icon" "$data/icons/$icon"
    done
    {
        grep -v '^Exec=' "$folder/share/applications/$id.desktop"
        printf 'Exec="%s"\n' "$folder/bin/leftovers-app"
    } >"$data/applications/$id.desktop"

    say "Installed Leftovers $version in $folder."
    link "$folder/bin" leftovers leftovers-app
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
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    bin=$HOME/.local/bin
    if [ "${1:-}" = uninstall ]; then
        uninstall
        return
    fi
    question="Leftovers $version is ready. Close Leftovers and update now? [Y/n]"
    case $(uname -s) in
        Darwin) install_macos ;;
        Linux) install_linux ;;
        *) fail "this script is for macOS and Linux. For Windows, see $page" ;;
    esac
}

main "$@"
