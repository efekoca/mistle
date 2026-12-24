#!/bin/bash
# Keep versioned DMGs, matching .txt/.md/.html notes and the last signed appcast.xml
# together. Add a release, then run SPARKLE_KEY_FILE=/path/to/key scripts/appcast.sh <dir>.
# release.sh puts the feed on GitHub together with the new DMG and its .delta files.
set -euo pipefail
[[ $# == 1 && -d "$1" ]] || { echo "Usage: scripts/appcast.sh <releases-dir>" >&2; exit 1; }
[[ -f "${SPARKLE_KEY_FILE:-}" && "$SPARKLE_KEY_FILE" != - ]] || {
    echo "Set SPARKLE_KEY_FILE to the private key file." >&2
    exit 1
}
dir=$(cd "$1" && pwd -P)
work=$(mktemp -d "$dir/.appcast.XXXXXX")
trap 'rm -rf "$work"' EXIT
"$(dirname "$0")/fetch-sparkle.sh" "$work/sdk"
bin="$work/sdk/bin"
sign=("$bin/sign_update" --ed-key-file "$SPARKLE_KEY_FILE")
if [[ -f "$dir/appcast.xml" ]]; then
    "${sign[@]}" --verify "$dir/appcast.xml"
fi

# generate_appcast may move older archives to old_updates. Work on a private staging tree.
stage="$work/releases"
mkdir "$stage"
shopt -s nullglob
images=("$dir"/*.dmg)
(( ${#images[@]} )) || { echo "No release DMGs found." >&2; exit 1; }
for image in "${images[@]}"; do
    [[ ! -L "$image" && ! "$image" -ef "$SPARKLE_KEY_FILE" ]] || exit 1
    xcrun stapler validate "$image"
    ln "$image" "$stage/"
    for note in "${image%.dmg}".{txt,md,html}; do
        [[ -f "$note" ]] || continue
        [[ ! -L "$note" && ! "$note" -ef "$SPARKLE_KEY_FILE" ]] || exit 1
        cp "$note" "$stage/"
    done
done
"$bin/generate_appcast" --ed-key-file "$SPARKLE_KEY_FILE" --embed-release-notes \
    --maximum-versions 0 --maximum-deltas 5 "$stage"
"${sign[@]}" --verify "$stage/appcast.xml"

# Sparkle accepts one URL prefix, but GitHub stores each release under its own tag.
python3 - "$stage/appcast.xml" "$dir/appcast.xml" "${#images[@]}" <<'PY'
from pathlib import Path
import re
import sys
from urllib.parse import urlsplit
from xml.dom.minidom import parse

feed, previous = map(Path, sys.argv[1:3])
def value(node, tag):
    return node.getElementsByTagName("sparkle:" + tag)[0].firstChild.data

def signature(entry):
    return entry.getElementsByTagName("enclosure")[0].getAttribute("sparkle:edSignature")

def items(doc):
    result = {}
    for item in doc.getElementsByTagName("item"):
        version = value(item, "shortVersionString")
        build = int(value(item, "version"))
        if not re.fullmatch(r"[0-9]+(?:\.[0-9]+)*", version) or build <= 0 or build in result:
            sys.exit("Invalid version or duplicate CFBundleVersion")
        result[build] = (version, item)
    return result

doc = parse(str(feed))
updates = items(doc)
if len(updates) != int(sys.argv[3]):
    sys.exit("Each DMG must produce a distinct update. Check signing keys and CFBundleVersion.")
ordered = sorted(updates, key=lambda n: tuple(map(int, updates[n][0].split("."))))
if ordered != sorted(updates):
    sys.exit("CFBundleVersion must increase with each release")
if previous.exists():
    old = parse(str(previous))
    if value(old, "bundleIdentifier") != value(doc, "bundleIdentifier"):
        sys.exit("The bundle identifier changed")
    published = items(old)
    last = max(published)
    if max(updates) <= last:
        sys.exit(f"CFBundleVersion must be greater than {last}")
    if last not in updates:
        sys.exit(f"Keep the previous DMG (build {last}) for delta generation")

    for build, (_, item) in updates.items():
        if build > last:
            continue
        if build not in published:
            sys.exit(f"New build {build} must be greater than {last}")
        if signature(item) != signature(published[build][1]):
            sys.exit(f"Archive for published build {build} changed")

for build, (version, item) in updates.items():
    enclosures = item.getElementsByTagName("enclosure")
    if build == max(updates) and len(updates) > 1 and len(enclosures) < 2:
        sys.exit("No delta generated for the latest release")
    for entry in enclosures:
        if not entry.getAttribute("sparkle:edSignature"):
            sys.exit("Unsigned enclosure")
        name = urlsplit(entry.getAttribute("url")).path.split("/")[-1]
        entry.setAttribute("url", f"https://github.com/efekoca/mistle/releases/download/v{version}/{name}")
feed.write_bytes(doc.toxml(encoding="utf-8"))
PY
"${sign[@]}" "$stage/appcast.xml"
"${sign[@]}" --verify "$stage/appcast.xml"
for delta in "$stage"/*.delta; do mv "$delta" "$dir/"; done
mv "$stage/appcast.xml" "$dir/"
