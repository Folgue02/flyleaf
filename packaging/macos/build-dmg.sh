#!/bin/sh
# Builds Flyleaf.app and packs it into a disk image for macOS. Run on a Mac.
#
#   packaging/macos/build-dmg.sh              for this Mac's processor
#   packaging/macos/build-dmg.sh --universal  for both Apple silicon and Intel
#
# Result: packaging/macos/out/Flyleaf-<version>.dmg. Open it and drag Flyleaf to
# Applications.
#
# Signing: set CODESIGN_IDENTITY to a "Developer ID Application: ..." identity
# to sign for distribution; without it the app gets an ad-hoc signature, which
# runs on the Mac that built it, while other Macs will ask the user to allow it
# in System Settings > Privacy & Security. Notarization is a separate step:
#   xcrun notarytool submit out/Flyleaf-<version>.dmg --keychain-profile <name> --wait
#   xcrun stapler staple out/Flyleaf-<version>.dmg

set -eu

[ "$(uname -s)" = Darwin ] || { echo "This script must be run on macOS." >&2; exit 1; }

root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
here="$root/packaging/macos"
out="$here/out"
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
[ -n "$version" ] || { echo "No version found in Cargo.toml" >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=11.0

cd "$root"
mkdir -p "$out"
if [ "${1:-}" = "--universal" ]; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    cargo build --release --locked --target aarch64-apple-darwin
    cargo build --release --locked --target x86_64-apple-darwin
    binary="$out/flyleaf-universal"
    lipo -create -output "$binary" \
        target/aarch64-apple-darwin/release/flyleaf \
        target/x86_64-apple-darwin/release/flyleaf
else
    cargo build --release --locked
    binary="$root/target/release/flyleaf"
fi

# Assemble in a fresh temporary folder, then move the results into place.
stage=$(mktemp -d "${TMPDIR:-/tmp}/flyleaf-dmg.XXXXXX")
trap 'rm -rf -- "${stage:?}"' EXIT
app="$stage/Flyleaf.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/flyleaf"
chmod 755 "$app/Contents/MacOS/flyleaf"
cp "$root/packaging/icons/flyleaf.icns" "$app/Contents/Resources/flyleaf.icns"
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
cp "$root/assets/fonts/patrick-hand/OFL.txt" "$app/Contents/Resources/PatrickHand-OFL.txt"
sed "s/@VERSION@/$version/g" "$here/Info.plist" > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"
plutil -lint "$app/Contents/Info.plist"

if [ -n "${CODESIGN_IDENTITY:-}" ]; then
    codesign --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$app"
else
    codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

ln -s /Applications "$stage/Applications"
dmg="$out/Flyleaf-$version.dmg"
# -ov replaces a disk image left by an earlier run.
hdiutil create -volname "Flyleaf" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg"
if [ -n "${CODESIGN_IDENTITY:-}" ]; then
    codesign --force --timestamp --sign "$CODESIGN_IDENTITY" "$dmg"
fi
echo "Disk image written to $dmg"
