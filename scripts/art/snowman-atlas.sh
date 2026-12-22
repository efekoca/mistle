#!/bin/bash
# Offline only. The build converts the checked-in 6× sRGB sheet to Display P3.
set -euo pipefail
cd "$(dirname "$0")/../../assets/art"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}
pixels=../../scripts/art/snowman-pixels.swift

paint() {
    local token
    token=$(plutil -extract "fabric.$1.$2" raw -o - placement.json)
    plutil -extract "$token.hex" raw -o - tokens.json
}
ruby=$(paint default color)
gold=$(paint default fill)
sapphire=$(paint alternate color)
silver=$(paint alternate fill)
{
    # Scale the viewBox directly to avoid clipping in tiny headless windows.
    echo '<svg xmlns="http://www.w3.org/2000/svg" width="960" height="576" viewBox="0 0 160 96">'
    for art in hats.svg scarf.svg face.svg; do
        sed '1d;$d' "$art"
    done
    swift "$pixels" --uses "$ruby" "$gold" "$sapphire" "$silver"
    echo '</svg>'
} > "$tmp/snowman.svg"

"$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
    --no-first-run --disable-background-networking --disable-component-update --disable-sync \
    --host-resolver-rules="MAP * ~NOTFOUND" --force-color-profile=srgb --default-background-color=00000000 \
    --window-size=960,576 --force-device-scale-factor=1 --screenshot="$tmp/Snowman.png" "file://$tmp/snowman.svg"
sips --embedProfile "/System/Library/ColorSync/Profiles/sRGB Profile.icc" "$tmp/Snowman.png" >/dev/null
swift "$pixels" "$tmp/Snowman.png" "$tmp/snowman.bgra"
cp "$tmp/Snowman.png" Snowman.png
