#!/bin/bash
# Turns the current main branch into a draft GitHub release.
#
#   scripts/release.sh 0.1.0 "Developer ID Application: Name (TEAMID)" <notary-profile>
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
for coat in ginger grey black white; do
    [[ -f "assets/art/cat-3d/$coat.mcat" ]] || fail "Render the cat first: $coat.mcat is missing."
done
notes=$(awk -v head="## $version" 'index($0, "## ") == 1 { on = $0 == head; next } on' CHANGELOG.md)
[[ -n "${notes//[[:space:]]/}" ]] || fail "CHANGELOG.md has no \"## $version\" section."
MISTLE_REQUIRE_CAT=1 cargo test --workspace --locked

mkdir -p "$archive"
dmg="$archive/Mistle-$version.dmg"
[[ ! -e "$dmg" ]] || fail "$dmg already exists."

work=$(mktemp -d "$PWD/target/release-$version.XXXXXX")
trap 'rm -rf "$work"' EXIT
scripts/bundle.sh --output "$work/build/Mistle.app"
scripts/test-bundle-updates.sh "$work/build/Mistle.app"
scripts/test-bundle-events.sh "$work/build/Mistle.app"
SIGN="$identity" scripts/release-mac.sh "$work/build/Mistle.app" "$work/signed"
scripts/release-mac.sh notarize "$work/signed/Mistle.dmg" "$profile"

mv "$work/signed/Mistle.dmg" "$dmg"
printf '%s\n' "$notes" > "${dmg%.dmg}.md"
scripts/appcast.sh "$archive"

# The feed knows which deltas lead to this version.
files=()
while IFS= read -r name; do files+=("$archive/$name"); done \
    < <(grep -o "/$tag/[^\"]*" "$archive/appcast.xml" | sed 's|.*/||' | sort -u)
[[ " ${files[*]} " == *" $dmg "* ]] || fail "The feed does not offer $dmg."
(cd "$archive" && shasum -a 256 "${files[@]##*/}") > "$work/SHA256SUMS"
gh release create "$tag" --draft --target "$(git rev-parse HEAD)" --title "Mistle $version" \
    --notes-file "${dmg%.dmg}.md" "${files[@]}" "$work/SHA256SUMS"

cat <<DONE

$tag is a draft. To make it public:
  1. gh release edit $tag --draft=false
  2. Put $archive/appcast.xml on getmistle.app. Copies already installed find the update there.
DONE
