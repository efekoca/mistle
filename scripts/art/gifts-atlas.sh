#!/bin/bash
# Draws assets/art/Gifts.png from gifts.svg. With --check it only says whether they still match.
set -euo pipefail
cd "$(dirname "$0")/../../assets/art"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}

{
    echo '<svg xmlns="http://www.w3.org/2000/svg" width="108" height="44" viewBox="0 0 108 44">'
    echo '<defs>'
    sed '1d;$d' gifts.svg
    echo '</defs>'
    # Two clear points above and below keep linear filtering away from the next row.
    echo '<use href="#gift-1" x="1" y="8" width="34" height="34"/>'
    echo '<use href="#gift-2" x="37" y="2" width="28" height="40"/>'
    echo '<use href="#gift-3" x="67" y="12" width="40" height="30"/>'
    echo '</svg>'
} > "$tmp/gifts.svg"

"$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
    --disable-background-networking --force-color-profile=srgb --default-background-color=00000000 \
    --window-size=108,44 --force-device-scale-factor=3 \
    --screenshot="$tmp/Gifts.png" "file://$tmp/gifts.svg" 2>/dev/null

if [[ "${1-}" == --check ]]; then
    python3 ../../scripts/art/png.py same Gifts.png "$tmp/Gifts.png"
else
    cp "$tmp/Gifts.png" Gifts.png
fi
