#!/bin/sh
# Installs Flyleaf on Linux: the program, a menu entry and its icons. If it is
# installed already, it is updated where it is.
#
#   packaging/linux/install.sh              install for this user (~/.local)
#   sudo packaging/linux/install.sh --system  install for everyone (/usr/local)
#   packaging/linux/install.sh --uninstall  remove it again (add --system or
#                                           --prefix to match the install)
#
# Options:
#   --user         for this user, even if it is installed for everyone
#   --prefix DIR   install under DIR instead; give it again to update that one
#   --no-build     use the existing target/release/flyleaf, do not run cargo
# DESTDIR is honoured for packaging.
#
# Building needs Rust (https://rustup.rs) and the ALSA development files
# (alsa-lib on Arch, libasound2-dev on Debian/Ubuntu, alsa-lib-devel on Fedora).

set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
prefix=
uninstall=0
replaced=0
build=1
program="$root/target/release/flyleaf"
# A downloaded release comes with the finished program.
if [ -x "$root/bin/flyleaf" ]; then
    program="$root/bin/flyleaf"
    build=0
fi

while [ $# -gt 0 ]; do
    case "$1" in
        --system) prefix=/usr/local ;;
        --user) prefix="$HOME/.local" ;;
        --prefix) [ $# -ge 2 ] || { echo "--prefix needs a directory" >&2; exit 2; }
                  prefix=$2; shift ;;
        --prefix=*) prefix=${1#--prefix=} ;;
        --uninstall) uninstall=1 ;;
        # Used below: this user's copy makes way for one for everyone.
        --replaced) uninstall=1; replaced=1 ;;
        --no-build) build=0 ;;
        -h|--help) sed -n '2,18p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "Unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

installed_in() { [ -e "$1/bin/flyleaf" ] && [ -e "$1/share/applications/flyleaf.desktop" ]; }

# Not told where: where it is already, so that there is never a second, older
# copy that opens instead of the new one.
if [ -z "$prefix" ]; then
    prefix="$HOME/.local"
    if [ -z "${DESTDIR:-}" ] && installed_in /usr/local; then
        if [ "$uninstall" -eq 0 ] || ! installed_in "$prefix"; then
            prefix=/usr/local
        fi
    fi
    if [ "$prefix" = /usr/local ] && [ "$(id -u)" -ne 0 ]; then
        again="--system"
        [ "$uninstall" -eq 0 ] || again="--system --uninstall"
        [ "$build" -eq 1 ] || again="$again --no-build"
        echo "Flyleaf is installed for everyone on this computer, so this needs an administrator."
        # shellcheck disable=SC2086
        if command -v sudo >/dev/null 2>&1 && sudo -- "$0" $again; then
            exit 0
        fi
        echo "Nothing was changed. To install it only for you: ./install.sh --user" >&2
        exit 1
    fi
fi
# The menu entry needs the full path.
case "$prefix" in /*) ;; *) prefix="$(pwd)/$prefix" ;; esac
dest="${DESTDIR:-}$prefix"
bin="$dest/bin"
apps="$dest/share/applications"
icons="$dest/share/icons/hicolor"
sizes="48 128 256 512"

refresh() {
    # Not when staging into DESTDIR: the package manager does that on install.
    [ -z "${DESTDIR:-}" ] || return 0
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database -q "$apps" 2>/dev/null || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -q -t -f "$icons" 2>/dev/null || true
    fi
}

if [ "$uninstall" -eq 1 ]; then
    # Take it out of Claude's settings again. With the program that came with
    # this script, as an older installed one does not know how.
    if [ "$replaced" -eq 0 ] && [ -z "${DESTDIR:-}" ] && [ "$(id -u)" -ne 0 ] && [ -x "$root/bin/flyleaf" ]; then
        "$root/bin/flyleaf" disconnect "$bin/flyleaf" || true
    fi
    # Only ever these named files, never a directory.
    rm -f -- "${bin:?}/flyleaf" "${apps:?}/flyleaf.desktop" "${icons:?}/scalable/apps/flyleaf.svg"
    rm -f -- "${dest:?}/share/licenses/flyleaf/PatrickHand-OFL.txt" "${dest:?}/share/licenses/flyleaf/LICENSE"
    for s in $sizes; do rm -f -- "${icons:?}/${s:?}x${s:?}/apps/flyleaf.png"; done
    refresh
    [ "$replaced" -eq 0 ] || exit 0
    echo "Flyleaf was removed from $prefix."
    echo "Your books and settings were kept (~/.local/share/flyleaf, ~/.config/flyleaf)."
    exit 0
fi

if [ "$build" -eq 1 ]; then
    if [ "$(id -u)" -eq 0 ]; then
        [ -x "$program" ] || {
            echo "Build first as your normal user (cargo build --release), then run this with sudo." >&2
            exit 1
        }
    else
        command -v cargo >/dev/null 2>&1 || { echo "cargo was not found: install Rust from https://rustup.rs" >&2; exit 1; }
        (cd "$root" && cargo build --release --locked)
    fi
fi
[ -x "$program" ] || { echo "target/release/flyleaf does not exist: build it first." >&2; exit 1; }

# In one step, also while the old one is open.
install -Dm755 "$program" "$bin/.flyleaf-new"
mv -f -- "$bin/.flyleaf-new" "$bin/flyleaf"
install -Dm644 "$root/packaging/linux/flyleaf.desktop" "$apps/flyleaf.desktop"
# With the full path: desktops often do not search ~/.local/bin, even when
# terminals do.
exec_path=$(printf '%s' "$prefix/bin/flyleaf" | sed 's/["`$]/\\\\&/g; s/%/%%/g')
case "$exec_path" in *[!A-Za-z0-9/._+-]*) exec_path="\"$exec_path\"" ;; esac
EXEC_PATH="$exec_path" awk '/^Exec=/ { print "Exec=" ENVIRON["EXEC_PATH"]; next } { print }' \
    "$root/packaging/linux/flyleaf.desktop" > "$apps/flyleaf.desktop"
install -Dm644 "$root/packaging/icons/flyleaf.svg" "$icons/scalable/apps/flyleaf.svg"
install -Dm644 "$root/LICENSE" "$dest/share/licenses/flyleaf/LICENSE"
install -Dm644 "$root/assets/fonts/patrick-hand/OFL.txt" "$dest/share/licenses/flyleaf/PatrickHand-OFL.txt"
for s in $sizes; do
    install -Dm644 "$root/packaging/icons/flyleaf-$s.png" "$icons/${s}x${s}/apps/flyleaf.png"
done
refresh

# A copy of their own would open instead of the one for everyone.
if [ "$prefix" = /usr/local ] && [ -z "${DESTDIR:-}" ] && [ "$(id -u)" -eq 0 ] &&
    [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != root ]; then
    sudo -H -u "$SUDO_USER" -- "$0" --prefix "$(getent passwd "$SUDO_USER" | cut -d: -f6)/.local" --replaced ||
        echo "The copy in the .local folder of $SUDO_USER could not be removed." >&2
fi

echo "Flyleaf was installed to $prefix. Start it from your application menu or run: flyleaf"
case ":$PATH:" in
    *":$prefix/bin:"*) ;;
    *) echo "Note: $prefix/bin is not on your PATH, so the 'flyleaf' command will not be found in a terminal." ;;
esac
