#!/bin/bash
# Extract only from the verified archive, even when the cache is warm.
set -euo pipefail
version=2.11.0
sha=34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e
cache="$(cd "$(dirname "$0")/.." && pwd)/target/sparkle"
archive="$cache/Sparkle-$version.tar.xz"
mkdir -p "$cache"
verified() {
    [[ -f "$1" && "$(shasum -a 256 "$1" | awk '{print $1}')" == "$sha" ]]
}
if ! verified "$archive"; then
    tmp=$(mktemp "$cache/.download.XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    curl --fail --location --retry 3 --proto '=https' \
        "https://github.com/sparkle-project/Sparkle/releases/download/$version/${archive##*/}" -o "$tmp"
    verified "$tmp" || { echo "Sparkle checksum mismatch" >&2; exit 1; }
    mv "$tmp" "$archive"
fi
mkdir "$1"
tar -xf "$archive" -C "$1" ./Sparkle.framework ./bin ./LICENSE
