#!/bin/bash
# Draws the menu bar and tray glyphs from their SVGs. With --check it only says whether they
# still match.
set -euo pipefail
png="$(cd "$(dirname "$0")" && pwd)/png.py"
cd "$(dirname "$0")/../../assets/art/brand/menubar"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}

for scale in 1 2 3; do
    for name in glyph glyph-paused; do
        "$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile-$name-$scale" \
            --no-first-run --disable-background-networking --force-color-profile=srgb \
            --default-background-color=00000000 --window-size=18,18 \
            --force-device-scale-factor=$scale \
            --screenshot="$tmp/$name@${scale}x.png" "file://$PWD/$name.svg" 2>/dev/null
    done
    # Windows has no dimmed state of its own for a tray icon.
    python3 "$png" dim 0.45 "$tmp/glyph-paused@${scale}x.png" "$tmp/glyph-paused-dim@${scale}x.png"
done

for drawn in "$tmp"/*.png; do
    if [[ "${1-}" == --check ]]; then
        python3 "$png" same "${drawn##*/}" "$drawn"
    else
        cp "$drawn" .
    fi
done
