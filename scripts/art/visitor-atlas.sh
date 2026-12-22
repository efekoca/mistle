#!/bin/bash
# Offline only. The build reads the checked-in sheet, never a browser profile.
set -euo pipefail
cd "$(dirname "$0")/../../assets/art"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}
pixels=../../scripts/art/visitor-pixels.swift
cloth=$(plutil -extract themes.winter.sapphire.hex raw -o - tokens.json)
trim=$(plutil -extract themes.winter.mint.hex raw -o - tokens.json)
{
    echo '<svg xmlns="http://www.w3.org/2000/svg" width="156" height="80" viewBox="0 0 156 80">'
    sed '1d;$d' visitor.svg
    swift "$pixels" --uses "$cloth" "$trim"
    echo '</svg>'
} > "$tmp/visitor.svg"
"$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
    --disable-background-networking --force-color-profile=srgb --default-background-color=00000000 \
    --window-size=156,80 --force-device-scale-factor=3 --screenshot="$tmp/tiles.png" "file://$tmp/visitor.svg"

profiles=/System/Library/ColorSync/Profiles
sips --embedProfileIfNone "$profiles/sRGB Profile.icc" "$tmp/tiles.png" >/dev/null
sips --matchTo "$profiles/Display P3.icc" "$tmp/tiles.png" --out "$tmp/Visitor.png" >/dev/null
swift "$pixels" "$tmp/Visitor.png" "$tmp/visitor.bgra"
cp "$tmp/Visitor.png" Visitor.png
