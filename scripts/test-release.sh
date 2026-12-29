#!/bin/bash
# Runs release.sh in a throwaway repository. The steps it calls are stand-ins that write down
# their names, so this checks the order and what a second run does after a failure.
set -euo pipefail
scripts=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/mistle-release.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
export STEPS="$tmp/steps" HOME="$tmp" MISTLE_RELEASE_HOME="$tmp/home" SPARKLE_KEY_FILE="$tmp/key"
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
touch "$SPARKLE_KEY_FILE"
mkdir -p "$tmp/bin" "$tmp/repo/scripts" "$tmp/repo/assets/art/cat-3d"
stub() { # <path> <body>, which fails while a file called fail-<name> exists
    printf '#!/bin/bash\nset -e\nname=%s\n[[ ! -e "$HOME/fail-$name" ]] || exit 9\n%s\n' "$(basename "$1")" "$2" > "$1"
    chmod +x "$1"
}

cd "$tmp/repo"
cp "$scripts/release.sh" scripts/
stub "$tmp/bin/cargo" '[[ -z "${MISTLE_CAT_CAPTURES-}" ]] || exit 1; echo "$name $1" >> "$STEPS"'
stub "$tmp/bin/gh" '[[ "$2" != view ]] || { [[ -e "$HOME/draft" ]]; exit; }
echo "gh $2" >> "$STEPS"; touch "$HOME/draft"; [[ ! -e "$HOME/fail-upload" ]] || exit 1
for f in "$@"; do f=${f%%#*}; [[ "$f" != /* || -f "$f" ]] || exit 1; echo "${f##*/}"; done > "$HOME/sent"
cp "${@: -1}" "$HOME/sums"'
stub scripts/notices.py :
stub scripts/bundle.sh '[[ "$VERSION" == 0.1.0 ]] || exit 1; mkdir -p "$2"; echo bundle >> "$STEPS"'
stub scripts/test-bundle-updates.sh 'echo updates >> "$STEPS"'
stub scripts/test-bundle-events.sh '[[ -z "${MISTLE_CAT_CAPTURES-}" ]] || exit 1; echo events >> "$STEPS"'
stub scripts/release-mac.sh 'if [[ "$1" == notarize ]]; then
    echo "notarize ${2%/*}" | sed "s| /.*||" >> "$STEPS"
    dmg=${@: -2:1}; touch "$dmg.notary-id"; [[ ! -e "$HOME/fail-notary" ]] || exit 1
else mkdir "$2"; echo signed > "$2/Mistle.dmg"; echo sign >> "$STEPS"; fi'
stub scripts/appcast.sh 'echo appcast >> "$STEPS"
echo "<a url=\"https://x/v0.1.0/Mistle-0.1.0.dmg\"/>" > "$1/appcast.xml"'
touch assets/art/cat-3d/{ginger,grey,black,white}.mcat
printf 'version = "0.1.0"\n' > Cargo.toml
printf '# Changelog\n\n## 0.1.0\n\nFirst.\n' > CHANGELOG.md
echo target > .gitignore
git init -qb main && git add . && git commit -qm t
git clone -q --bare . "$tmp/origin.git" && git remote add origin "$tmp/origin.git"

release() {
    MISTLE_CAT_CAPTURES=other VERSION=9.9.9 PATH="$tmp/bin:$PATH" \
        scripts/release.sh 0.1.0 "Developer ID Application: T" profile
}
expect() { # <what> <steps since the last call>
    local got; got=$(tr '\n' ',' < "$STEPS"); : > "$STEPS"
    [[ "$got" == "$2" ]] || { echo "FAIL: $1: $got" >&2; exit 1; }
}
fails() { if release > "$tmp/log" 2>&1; then echo "FAIL: $1 did not stop the release" >&2; exit 1; fi; }

touch "$tmp/fail-notary"; fails "a lost connection to the notary"
expect "first run" "cargo test,bundle,updates,events,sign,notarize,"
fails "a second lost connection"
expect "nothing is built or uploaded twice" "notarize --resume,"
rm "$tmp/fail-notary"; touch "$tmp/fail-upload"; fails "a failed upload"
expect "from the notary to GitHub" "notarize --resume,appcast,gh create,"
rm "$tmp/fail-upload"; release > /dev/null
expect "only the upload is left" "gh upload,"
sum=$(echo signed | shasum -a 256 | cut -d' ' -f1)
for dmg in Mistle-0.1.0.dmg Mistle.dmg; do
    grep -qx "$dmg" "$tmp/sent" && grep -qx "$sum  $dmg" "$tmp/sums" \
        || { echo "FAIL: $dmg did not go up with its checksum" >&2; exit 1; }
done
grep -qx appcast.xml "$tmp/sent" || { echo "FAIL: the update feed did not go up" >&2; exit 1; }
[[ -z "$(ls target)" ]] || { echo "FAIL: the finished build was left behind" >&2; exit 1; }
fails "a version that is already in the archive"
expect "a finished version" ""

git commit -q --allow-empty -m "another commit" && git push -q origin main
fails "the same version from another commit"
expect "another commit" ""
echo "Verified the release order and that an interrupted release goes on."
