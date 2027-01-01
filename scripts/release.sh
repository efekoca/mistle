#!/bin/bash
# Turns the current main branch into a draft GitHub release.
#
#   scripts/release.sh 0.1.0 "Developer ID Application: Name (TEAMID)" <notary-profile>
#
# First merge a commit that sets the version in Cargo.toml, updates Cargo.lock with
# cargo update --workspace and names the Unreleased section of the changelog after it.
#
# Everything secret stays on this Mac: the Developer ID in the keychain, the notary
# profile (xcrun notarytool store-credentials) and the Sparkle key. The release folder
# keeps every published DMG, because the next update is made as a delta from them.
set -euo pipefail
cd "$(dirname "$0")/.."

[[ $# == 3 && "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || {
    sed -n '4s/^#  *//p' "$0" >&2
    exit 1
}
version=$1 identity=$2 profile=$3 tag="v$1"
home="${MISTLE_RELEASE_HOME:-$HOME/.config/mistle-release}"
export SPARKLE_KEY_FILE="${SPARKLE_KEY_FILE:-$home/sparkle-ed25519.key}"
archive="$home/releases"
fail() { echo "$*" >&2; exit 1; }

[[ -f "$SPARKLE_KEY_FILE" ]] || fail "The Sparkle key is missing: $SPARKLE_KEY_FILE"
[[ "$(git branch --show-current)" == main && -z "$(git status --porcelain)" ]] \
    || fail "Release from a clean main branch."
git fetch --quiet origin main --tags
[[ "$(git rev-parse HEAD)" == "$(git rev-parse origin/main)" ]] || fail "Push main first."
! git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null || fail "$tag already exists."
grep -qx "version = \"$version\"" Cargo.toml || fail "Set the version in Cargo.toml to $version."
scripts/notices.py --check
[[ -f assets/art/cat-3d/kiri.mcat ]] || fail "Build the cat first: kiri.mcat is missing."
notes=$(awk -v head="## $version" 'index($0, "## ") == 1 { on = $0 == head; next } on' CHANGELOG.md)
[[ -n "${notes//[[:space:]]/}" ]] || fail "CHANGELOG.md has no \"## $version\" section."

mkdir -p "$archive"
dmg="$archive/Mistle-$version.dmg"
# Kept until the draft exists. A run cut short while Apple checks the DMG or while GitHub
# receives it goes on from there when the same command is run again.
work="$PWD/target/release-$version-$(git rev-parse --short HEAD)"
signed="$work/signed/Mistle.dmg"
[[ ! -e "$dmg" || "$dmg" -ef "$signed" ]] || fail "$dmg already exists."

if [[ ! -f "$signed" ]]; then
    # Test the captures going into this bundle, including in the event smoke test. Metal says
    # when a buffer is missing or too short.
    unset MISTLE_CAT_CAPTURES
    MTL_DEBUG_LAYER=1 MISTLE_REQUIRE_CAT=1 cargo test --workspace --locked
    rm -rf "$work"
    VERSION="$version" scripts/bundle.sh --output "$work/build/Mistle.app"
    scripts/test-bundle-updates.sh "$work/build/Mistle.app"
    scripts/test-bundle-events.sh "$work/build/Mistle.app"
    SIGN="$identity" scripts/release-mac.sh "$work/build/Mistle.app" "$work/signed"
fi
if [[ ! -e "$dmg" ]]; then
    resume=
    if [[ -f "$signed.notary-id" ]]; then resume=--resume; fi
    scripts/release-mac.sh notarize $resume "$signed" "$profile"
    ln "$signed" "$dmg"
fi
if ! grep -qs "/$tag/" "$archive/appcast.xml"; then
    printf '%s\n' "$notes" > "${dmg%.dmg}.md"
    scripts/appcast.sh "$archive"
fi

# The feed knows which deltas lead to this version.
files=()
while IFS= read -r name; do files+=("$archive/$name"); done \
    < <(grep -o "/$tag/[^\"]*" "$archive/appcast.xml" | sed 's|.*/||' | sort -u)
[[ " ${files[*]} " == *" $dmg "* ]] || fail "The feed does not offer $dmg."
shasum -a 256 "${files[@]}" "$signed" | sed 's|  .*/|  |' > "$work/SHA256SUMS"
# The website links to releases/latest/download/Mistle.dmg, a name that no version changes, and
# getmistle.app/appcast.xml redirects to releases/latest/download/appcast.xml.
files+=("$signed#Mac: Mistle.dmg" "$archive/appcast.xml" "$work/SHA256SUMS")
if gh release view "$tag" >/dev/null 2>&1; then
    gh release upload "$tag" --clobber "${files[@]}"
else
    gh release create "$tag" --draft --target "$(git rev-parse HEAD)" --title "Mistle $version" \
        --notes-file "${dmg%.dmg}.md" "${files[@]}"
fi
rm -rf "$work"

cat <<DONE

$tag is a draft. To make it public, for new downloads and installed copies alike:
  gh release edit $tag --draft=false --latest=false
  scripts/release-linux.sh $version
The second step packs it for Linux and makes it the latest release, which is where the website and
installed copies look. Without Linux: gh release edit $tag --latest
DONE
