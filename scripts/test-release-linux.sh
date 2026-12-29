#!/bin/bash
# Runs release-linux.sh with a stand-in for GitHub and a key of its own, and has Mistle read the
# announcement it makes.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
tmp=$(mktemp -d "${TMPDIR:-/tmp}/mistle-release-linux.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/repo/scripts" "$tmp/public"
cp scripts/release-linux.sh "$tmp/repo/scripts/"
printf '#!/bin/bash\nexec "%s/scripts/fetch-sparkle.sh" "$1"\n' "$root" > "$tmp/repo/scripts/fetch-sparkle.sh"
chmod +x "$tmp/repo/scripts/fetch-sparkle.sh"

export STEPS="$tmp/steps" PUBLIC="$tmp/public" FAIL="$tmp/fail" NOTES="$tmp/notes" SPARKLE_KEY_FILE="$tmp/key"
cat > "$tmp/bin/gh" <<'E2'
#!/bin/bash
set -e
echo "$1 $2" >> "$STEPS"
case "$1 $2" in
    "release view") if [[ "$*" == *body* ]]; then cat "$NOTES"; else echo false; fi ;;
    "release edit") printf '%s\n' "${@: -1}" > "$NOTES" ;;
    "workflow run") echo "https://github.com/efekoca/mistle/actions/runs/42" ;;
    "run watch") [[ "$3" == 42 && ! -e "$FAIL" ]] ;;
    "run download")
        for m in x86_64:amd64 aarch64:arm64; do
            dir="${@: -1}/linux-packages-${m%:*}"
            mkdir -p "$dir"
            echo "image for $m" > "$dir/Mistle-${m%:*}.AppImage"
            echo blocks > "$dir/Mistle-${m%:*}.AppImage.blocks"
            echo "deb for $m" > "$dir/mistle_${m#*:}.deb"
        done ;;
    "release download") cp "$PUBLIC/SHA256SUMS" SHA256SUMS 2>/dev/null || echo "0  Mistle.dmg" > SHA256SUMS ;;
    "release upload") shift 4; cp "${@%%#*}" "$PUBLIC" ;;
esac
E2
chmod +x "$tmp/bin/gh"
head -c 32 /dev/urandom | base64 > "$SPARKLE_KEY_FILE"
release() { PATH="$tmp/bin:$PATH" "$tmp/repo/scripts/release-linux.sh" 99.0.0 > "$tmp/log" 2>&1; }
fail() { echo "FAIL: $*" >&2; cat "$tmp/log" >&2; exit 1; }

echo "- Something new" > "$NOTES"
touch "$FAIL"
! release || fail "a failed run did not stop the release"
rm "$FAIL"
release || fail "the release"
[[ "$(grep -c "workflow run" "$STEPS")" == 1 ]] || fail "it was packed twice"
[[ "$(ls "$PUBLIC" | LC_ALL=C sort | xargs)" == "Mistle-aarch64.AppImage Mistle-aarch64.AppImage.blocks Mistle-x86_64.AppImage Mistle-x86_64.AppImage.blocks SHA256SUMS linux-update.txt mistle_amd64.deb mistle_arm64.deb" ]] || fail "$(ls "$PUBLIC")"
(cd "$PUBLIC" && grep -v dmg SHA256SUMS | shasum -a 256 --check --quiet) || fail "the checksums"
[[ "$(tail -1 "$STEPS")" == "release edit" ]] || fail "it became the latest release too soon, or never"
release || fail "the same release again"
[[ "$(wc -l < "$PUBLIC/SHA256SUMS" | xargs)" == 5 ]] || fail "the checksums: $(cat "$PUBLIC/SHA256SUMS")"

[[ "$(grep -c "Which file to download" "$NOTES")" == 1 && "$(tail -1 "$NOTES")" == "- Something new" ]] || fail "the notes: $(cat "$NOTES")"

swift - "$SPARKLE_KEY_FILE" > "$tmp/public.hex" <<'E2'
import CryptoKit
import Foundation
let text = try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8)
let seed = Data(base64Encoded: text.trimmingCharacters(in: .whitespacesAndNewlines))!
let key = try Curve25519.Signing.PrivateKey(rawRepresentation: seed)
print(key.publicKey.rawRepresentation.map { String(format: "%02x", $0) }.joined())
E2
MISTLE_ANNOUNCED="$PUBLIC" MISTLE_ANNOUNCED_KEY=$(cat "$tmp/public.hex") \
    cargo test --locked -p platform-linux --lib update::tests::a_release_is_announced > "$tmp/log" 2>&1 &&
    grep -q "1 passed" "$tmp/log" || fail "Mistle doesn't take the announcement"
echo "Verified the Linux packages' way into a release."
