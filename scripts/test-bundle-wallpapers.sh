#!/bin/bash
# Without an app, test resource assembly alone. With an app, verify a signed build read-only.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
winter="$root/assets/art/wallpapers/winter"
case $# in
    0)
        work=$(mktemp -d "${TMPDIR:-/tmp}/mistle-wallpapers.XXXXXX")
        trap 'rm -rf "$work"' EXIT
        app="$work/Mistle.app"
        mkdir -p "$app/Contents/Resources" "$app/Contents/Helpers/Home.app/Contents/Resources"
        swift "$root/scripts/bundle-wallpapers.swift" "$winter" "$app"
        ;;
    1) app=$1 ;;
    *) echo "Usage: scripts/test-bundle-wallpapers.sh [<path>/Mistle.app]" >&2; exit 1 ;;
esac

main="$app/Contents/Resources/Wallpapers"
home="$app/Contents/Helpers/Home.app/Contents/Resources/Wallpapers"
shopt -s nullglob dotglob
check_count() {
    local directory=$1 expected=$2
    local entries=("$directory"/*)
    if [[ -L "$directory" || ${#entries[@]} -ne $expected ]]; then
        echo "Expected exactly $expected files in $directory" >&2
        exit 1
    fi
}
check_count "$main" 12
check_count "$home" 8

check_copy() {
    if [[ ! -f "$2" || -L "$2" ]] || ! cmp -s "$1" "$2"; then
        echo "Missing or incorrect wallpaper copy: $2 (expected $1)" >&2
        exit 1
    fi
}

for id in alpine-village pine-valley aurora-fjord lantern-bridge; do
    check_copy "$winter/$id/16x9.heic" "$main/$id-3840x2160.heic"
    check_copy "$winter/$id/16x10.heic" "$main/$id-3840x2400.heic"
    check_copy "$winter/$id/21x9.heic" "$main/$id-5120x2160.heic"
    check_copy "$winter/$id/preview-day.jpg" "$home/$id-day.jpg"
    check_copy "$winter/$id/preview-night.jpg" "$home/$id-night.jpg"
done
if [[ $# -eq 1 ]]; then
    check_copy "$root/assets/art/Tree.png" "$app/Contents/Helpers/Home.app/Contents/Resources/Tree.png"
    codesign --verify --deep --strict "$app"
    swift - "$app/Contents/Helpers/Home.app/Contents/Resources/Aurora.metallib" <<'SWIFT'
import Foundation
import Metal
let url = URL(fileURLWithPath: CommandLine.arguments[1])
guard FileManager.default.isReadableFile(atPath: url.path) else { exit(1) }
if let device = MTLCreateSystemDefaultDevice() {
    let library = try device.makeLibrary(URL: url)
    let functions = ["aurora", "cozy", "water_detail", "snow_detail"].flatMap { [$0 + "_vs", $0 + "_fs"] }
    for name in functions where library.makeFunction(name: name) == nil {
        fputs("Missing wallpaper preview function in Home: \(name)\n", stderr)
        exit(1)
    }
}
SWIFT
fi
echo "Verified twelve dynamic wallpapers and eight original previews."
