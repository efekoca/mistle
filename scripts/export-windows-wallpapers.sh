#!/bin/bash
# Exports every winter dynamic HEIC under assets/art/wallpapers/winter into 8-bit sRGB JPEGs
# and per-scene/size JSON schedules for Windows packaging.
#
# Command:
#   scripts/export-windows-wallpapers.sh [output-dir]
#   QUALITY=0.92 scripts/export-windows-wallpapers.sh target/windows-wallpapers
#
# Defaults:
#   output-dir: target/windows-wallpapers (not committed; picked up by Windows packaging)
#   QUALITY:    0.92
set -euo pipefail

case $# in
    0) output=target/windows-wallpapers ;;
    1)
        if [[ "$1" == "-h" || "$1" == "--help" ]]; then
            sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
        fi
        output=$1
        ;;
    *)
        echo "Usage: scripts/export-windows-wallpapers.sh [output-dir]" >&2
        exit 1
        ;;
esac

cd "$(dirname "$0")/.."
while [[ "$output" == */ ]]; do output=${output%/}; done
[[ -n "$output" ]] || { echo "Choose a wallpaper output directory." >&2; exit 1; }
[[ "$output" = /* ]] || output="$PWD/$output"
quality=${QUALITY:-0.92}

mkdir -p "$(dirname "$output")"
stage=$(mktemp -d "$(dirname "$output")/.windows-wallpapers.XXXXXX")
trap 'rm -rf "$stage"' EXIT

swift run --package-path tools/dynamic-heic -c release dynamic-heic \
    export assets/art/wallpapers/winter "$stage" --quality "$quality"

mkdir -p "$output"
mv -f "$stage"/* "$output/"

size=$(du -sh "$output" | awk '{print $1}')
echo "Exported Windows wallpapers to $output ($size)"
