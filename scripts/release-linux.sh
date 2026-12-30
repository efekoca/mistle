#!/bin/bash
# Adds the Linux packages to a release that is already public, and makes it the latest one.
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
packages=({Mistle-x86_64,Mistle-aarch64}.AppImage mistle_{amd64,arm64}.deb)

# A run cut short goes on from here with the packages it already has.
if [[ ! -d "$work/packages" ]]; then
    mkdir -p "$work"
    [[ -s "$work/run" ]] ||
        gh workflow run linux.yml --field "release=$tag" | grep -o '[0-9]*$' > "$work/run" ||
        fail "GitHub didn't say which run packs $tag."
    gh run watch "$(cat "$work/run")" --exit-status --compact ||
        fail "Packing failed. Delete $work to pack again."
    rm -rf "$work/part"
    gh run download "$(cat "$work/run")" --pattern 'linux-packages-*' --dir "$work/part"
    mkdir "$work/part/all"
    mv "$work"/part/linux-packages-*/* "$work/part/all"
    mv "$work/part/all" "$work/packages"
fi
cd "$work/packages"
for file in "${packages[@]}" Mistle-{x86_64,aarch64}.AppImage.blocks; do
    [[ -f $file ]] || fail "$file is missing in $PWD."
done

image() { printf '"%s":{"size":%d,"sha256":"%s"}' "$1" "$(stat -f %z "$2")" "$(shasum -a 256 "$2" | cut -d' ' -f1)"; }
printf '{"version":"%s","images":{%s,%s}}\n' "$version" \
    "$(image x86_64 "${packages[0]}")" "$(image aarch64 "${packages[1]}")" > announcement
rm -rf "$work/sdk"
"$root/scripts/fetch-sparkle.sh" "$work/sdk"
sign=("$work/sdk/bin/sign_update" --ed-key-file "$key")
signature=$("${sign[@]}" -p announcement)
"${sign[@]}" --verify announcement "$signature"
{ base64 --decode <<< "$signature" | xxd -p -c 64; cat announcement; } > linux-update.txt

gh release download "$tag" --pattern SHA256SUMS --output SHA256SUMS --clobber
grep -vE '\.(AppImage|deb)$' SHA256SUMS > sums || true
shasum -a 256 "${packages[@]}" >> sums
mv sums SHA256SUMS
# The announcement goes last, when what it announces is there.
gh release upload "$tag" --clobber ./*.blocks SHA256SUMS \
    "Mistle-x86_64.AppImage#Linux, Intel or AMD: Mistle-x86_64.AppImage" \
    "Mistle-aarch64.AppImage#Linux, ARM: Mistle-aarch64.AppImage" \
    "mistle_amd64.deb#Debian and Ubuntu, Intel or AMD: mistle_amd64.deb" \
    "mistle_arm64.deb#Debian and Ubuntu, ARM: mistle_arm64.deb"
gh release upload "$tag" --clobber linux-update.txt

notes=$(gh release view "$tag" --json body --jq .body)
files="https://github.com/efekoca/mistle/releases/download/$tag"
[[ "$notes" == *"### Which file to download"* ]] || notes="### Which file to download

| Your computer | File |
| --- | --- |
| Mac | [Mistle.dmg]($files/Mistle.dmg) |
| Windows | [Microsoft Store](https://apps.microsoft.com/detail/9NFV7KSD8BFF) |
| Linux, Intel or AMD | [Mistle-x86_64.AppImage]($files/Mistle-x86_64.AppImage) |
| Linux, ARM | [Mistle-aarch64.AppImage]($files/Mistle-aarch64.AppImage) |

On Linux you need GNOME 43 or later, or KDE Plasma 6.3 or later. On GNOME, Mistle asks you to log out once, and it snows from the next login on. Most Linux computers have an Intel or AMD processor. On Debian 12, Ubuntu 24.04 and their later versions, the .deb for [Intel or AMD]($files/mistle_amd64.deb) or for [ARM]($files/mistle_arm64.deb) is the better choice, as it also installs what the settings window needs. On other systems Mistle tells you if a package is missing. The other files below are for updates.

### What's new

$notes"
gh release edit "$tag" --latest --notes "$notes"
rm -rf "$work"
echo "$tag has its Linux packages and is the latest release."
