#!/bin/sh
# Builds Flyleaf and packs it, with its installer, into a .tar.gz for Linux.
#
#   packaging/linux/build-tarball.sh             build, then pack
#   packaging/linux/build-tarball.sh --no-build  pack target/release/flyleaf, or
#                                                the program named in $BINARY
#
# Result: packaging/linux/out/flyleaf-<version>-linux-<processor>.tar.gz.
# Whoever downloads it unpacks it and runs ./install.sh; Rust is not needed.

set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
out="$root/packaging/linux/out"
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
[ -n "$version" ] || { echo "No version found in Cargo.toml" >&2; exit 1; }
name="flyleaf-$version-linux-$(uname -m)"

[ "${1:-}" = "--no-build" ] || (cd "$root" && cargo build --release --locked)

stage=$(mktemp -d "${TMPDIR:-/tmp}/flyleaf-tar.XXXXXX")
trap 'rm -rf -- "${stage:?}"' EXIT
top="$stage/$name"

# The same layout as the source, so that one install script serves both.
install -Dm755 "${BINARY:-$root/target/release/flyleaf}" "$top/bin/flyleaf"
install -Dm755 "$root/packaging/linux/install.sh" "$top/packaging/linux/install.sh"
install -Dm644 "$root/packaging/linux/flyleaf.desktop" "$top/packaging/linux/flyleaf.desktop"
install -Dm644 "$root/packaging/icons/flyleaf.svg" "$top/packaging/icons/flyleaf.svg"
for s in 48 128 256 512; do
    install -Dm644 "$root/packaging/icons/flyleaf-$s.png" "$top/packaging/icons/flyleaf-$s.png"
done
install -Dm644 "$root/assets/fonts/patrick-hand/OFL.txt" "$top/assets/fonts/patrick-hand/OFL.txt"
install -Dm644 "$root/LICENSE" "$top/LICENSE"
cat > "$top/install.sh" <<'SCRIPT'
#!/bin/sh
# Installs Flyleaf for this user. Options: --system, --uninstall, --help.
exec "$(dirname -- "$0")/packaging/linux/install.sh" "$@"
SCRIPT
chmod 755 "$top/install.sh"

mkdir -p "$out"
tar -C "$stage" --owner=0 --group=0 -czf "$out/$name.tar.gz" "$name"
echo "Archive written to $out/$name.tar.gz"
