#!/bin/bash
# Adds the Linux packages to a release that is already public.
#
#   scripts/release-linux.sh 0.1.0
#
# GitHub packs them from the release's tag, with Kiri's frames from its Mac app. What tells
# installed AppImages about them is signed here, because the key never leaves this Mac.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD

[[ $# == 1 && "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || {
    sed -n '4s/^#  *//p' "$0" >&2
    exit 1
}
version=$1 tag="v$1"
home="${MISTLE_RELEASE_HOME:-$HOME/.config/mistle-release}"
key="${SPARKLE_KEY_FILE:-$home/sparkle-ed25519.key}"
fail() { echo "$*" >&2; exit 1; }

[[ -f "$key" ]] || fail "The Sparkle key is missing: $key"
[[ "$(gh release view "$tag" --json isDraft --jq .isDraft)" == false ]] || fail "Publish $tag first."
work="$root/target/release-linux-$version"
packages=(Mistle-x86_64.AppImage mistle_amd64.deb)

# A run cut short goes on from here with the packages it already has.
if [[ ! -d "$work/packages" ]]; then
    mkdir -p "$work"
    [[ -s "$work/run" ]] ||
        gh workflow run linux.yml --field "release=$tag" | grep -o '[0-9]*$' > "$work/run" ||
        fail "GitHub didn't say which run packs $tag."
    gh run watch "$(cat "$work/run")" --exit-status --compact ||
        fail "Packing failed. Delete $work to pack again."
    rm -rf "$work/part"
    gh run download "$(cat "$work/run")" --name linux-packages --dir "$work/part"
    mv "$work/part" "$work/packages"
fi
cd "$work/packages"
[[ -f ${packages[0]} && -f ${packages[1]} ]] || fail "A package is missing in $PWD."

sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
printf '{"version":"%s","images":{"x86_64":{"size":%d,"sha256":"%s"}}}\n' \
    "$version" "$(stat -f %z "${packages[0]}")" "$(sha "${packages[0]}")" > announcement
rm -rf "$work/sdk"
"$root/scripts/fetch-sparkle.sh" "$work/sdk"
sign=("$work/sdk/bin/sign_update" --ed-key-file "$key")
signature=$("${sign[@]}" -p announcement)
"${sign[@]}" --verify announcement "$signature"
{ base64 --decode <<< "$signature" | xxd -p -c 64; cat announcement; } > linux-update.txt

gh release download "$tag" --pattern SHA256SUMS --output SHA256SUMS --clobber
grep -v 'Mistle-x86_64\.AppImage\|mistle_amd64\.deb' SHA256SUMS > sums || true
shasum -a 256 "${packages[@]}" >> sums
mv sums SHA256SUMS
# The announcement goes last, when what it announces is there.
gh release upload "$tag" --clobber "${packages[@]}" SHA256SUMS
gh release upload "$tag" --clobber linux-update.txt
rm -rf "$work"
echo "$tag has its Linux packages."
