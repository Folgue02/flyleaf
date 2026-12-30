#!/usr/bin/env bash
# Builds the Linux and Windows installers on this computer and publishes them
# as a GitHub release. Run on Linux.
#
#   packaging/release.sh 1.2.0          release version 1.2.0
#   packaging/release.sh --build-only   only build the files, for the version in Cargo.toml
#
# A release starts from develop. Nothing leaves this computer until the files
# are built and you have said yes. If it stops halfway, run it again.
#
# macOS programs can only be built on a Mac. To add one to a release, run this
# there afterwards:
#   packaging/macos/build-dmg.sh --universal
#   gh release upload v1.2.0 packaging/macos/out/Flyleaf-1.2.0.dmg
#
# Uses half of the processor's cores; JOBS=12 packaging/release.sh ... for more.
#
# Needs, once:
#   gh auth login
#   docker                                   to build for Linux
#   clang and llvm, and for Windows:         rustup target add x86_64-pc-windows-msvc
#                                            cargo install --locked cargo-xwin
#   wine, with Inno Setup 6.3 or newer       https://jrsoftware.org/isdl.php
#                                            wine innosetup-6.x.x.exe

set -euo pipefail

repo=Folgue02/flyleaf
root=$(cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
jobs=${JOBS:-$(( ($(nproc) + 1) / 2 ))}
target=x86_64-pc-windows-msvc

die() { echo "error: $*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }
cargo_version() { sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -n 1; }

build_only=no
case "${1:-}" in
    --build-only) build_only=yes; version=$(cargo_version) ;;
    [0-9]*) version=$1 ;;
    *) sed -n '2,/^$/s/^# \{0,1\}//p' "$0"; exit 1 ;;
esac
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "'$version' is not a version such as 1.2.0"
tag="v$version"
branch="release/$version"
dist="$root/target/dist/$version"

# ------------------------------------------------------- is everything here?

missing=()
[ "$(uname -s)" = Linux ] || die "run this on Linux"
if ! command -v docker >/dev/null; then
    missing+=("docker")
elif ! docker info >/dev/null 2>&1; then
    missing+=("docker is installed, but is not running or you may not use it")
fi
for tool in clang llvm-rc cargo-xwin wine; do
    command -v "$tool" >/dev/null || missing+=("$tool")
done
rustup target list --installed | grep -qx "$target" || missing+=("rustup target add $target")
iscc=
for folder in "${WINEPREFIX:-$HOME/.wine}"/drive_c/{"Program Files (x86)","Program Files",users/*/AppData/Local/Programs}/"Inno Setup "*; do
    [ -f "$folder/ISCC.exe" ] && iscc="$folder/ISCC.exe"
done
[ -n "$iscc" ] || missing+=("Inno Setup, installed in wine: https://jrsoftware.org/isdl.php")
if [ $build_only = no ]; then
    gh auth status >/dev/null 2>&1 || missing+=("a GitHub login: gh auth login")
fi
if [ ${#missing[@]} -gt 0 ]; then
    echo "Still needed on this computer:" >&2
    printf '  - %s\n' "${missing[@]}" >&2
    exit 1
fi

# --------------------------------------------------------- the release branch

if [ $build_only = no ]; then
    [ -z "$(git status --porcelain)" ] || die "there are uncommitted changes"
    git fetch --quiet --tags origin
    if git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null; then
        die "$tag exists already"
    fi
    for b in main develop; do
        git merge-base --is-ancestor "origin/$b" "$b" || die "$b is behind GitHub; pull it first"
    done
    if git show-ref --quiet --verify "refs/heads/$branch"; then
        step "Continuing on $branch"
        git switch --quiet "$branch"
    else
        step "Starting $branch from develop"
        git switch --quiet --create "$branch" develop
    fi
    old=$(cargo_version)
    if [ "$old" != "$version" ]; then
        newest=$(printf '%s\n%s\n' "$old" "$version" | sort -V | tail -n 1)
        [ "$newest" = "$version" ] || die "$version is older than $old"
        sed -i "0,/^version *= *\".*\"/s//version = \"$version\"/" Cargo.toml
        sed -i "/^name = \"flyleaf\"\$/{n;s/^version = .*/version = \"$version\"/}" Cargo.lock
        git commit --quiet --message "Version $version" -- Cargo.toml Cargo.lock
    fi
fi

# --------------------------------------------------------------------- build

rm -rf -- "${dist:?}"
mkdir -p "$dist" target/linux-cargo

step "Linux ($jobs jobs)"
docker build --quiet --tag flyleaf-build packaging/linux >/dev/null
docker run --rm --user "$(id -u):$(id -g)" \
    --volume "$root:/src" --workdir /src \
    --env HOME=/tmp --env CARGO_HOME=/src/target/linux-cargo --env CARGO_TARGET_DIR=/src/target/linux \
    flyleaf-build cargo build --release --locked --jobs "$jobs"
BINARY="$root/target/linux/release/flyleaf" packaging/linux/build-tarball.sh --no-build
mv packaging/linux/out/flyleaf-"$version"-linux-*.tar.gz "$dist/"

step "Windows ($jobs jobs)"
cargo xwin build --release --locked --target "$target" --jobs "$jobs"
WINEDEBUG=-all wine "$iscc" "/DAppVersion=$version" "/DTarget=target\\$target\\release" \
    "$(WINEDEBUG=-all winepath --windows "$root/packaging/windows/flyleaf.iss")"
mv "packaging/windows/out/Flyleaf-$version-setup.exe" "$dist/"

(cd "$dist" && sha256sum -- *.tar.gz *.exe > SHA256SUMS.txt)
step "Built in $dist"
ls -lh "$dist"
[ $build_only = no ] || exit 0

# ------------------------------------------------------------------- publish

echo
read -rp "Publish Flyleaf $version on GitHub for everyone? [y/N] " answer
if [[ ! $answer =~ ^[yY]$ ]]; then
    echo "Nothing was published. You are on $branch; run this again to continue."
    exit 0
fi

step "Merging into main and develop"
git switch --quiet main
git merge --quiet --no-ff --message "Merge branch '$branch'" "$branch"
git tag --annotate "$tag" --message "Flyleaf $version"
git switch --quiet develop
git merge --quiet --no-ff --message "Merge tag '$tag' into develop" "$tag"
git branch --quiet --delete "$branch"

# From here on a retry cannot start over, so say how to finish by hand.
trap 'echo "Not finished. To continue: git push origin main develop $tag; then gh release create $tag $dist/* --repo $repo --verify-tag --generate-notes --title \"Flyleaf $version\"" >&2' ERR
step "Uploading"
git push origin main develop "$tag"
gh release create "$tag" "$dist"/* --repo "$repo" --verify-tag --generate-notes --title "Flyleaf $version"
echo "Published: https://github.com/$repo/releases/tag/$tag"
