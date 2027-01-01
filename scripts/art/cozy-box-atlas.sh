#!/bin/bash
# Two rows with the same ground point, so the cat can sit between them. At six pixels for each
# point it stays sharp when it is drawn twice as large.
set -euo pipefail
cd "$(dirname "$0")/../../assets/art"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}

{
    sed -n '1s/viewBox="[^"]*"/width="108" height="82" viewBox="0 0 108 82"/p' cozy-box.svg
    echo '<defs>'
    sed '1d;$d' cozy-box.svg
    echo '</defs>'
    for part in shadow back bed; do
        echo "<use href=\"#$part\" x=\"52\" y=\"38\"/>"
    done
    for part in front bow drape; do
        echo "<use href=\"#$part\" x=\"52\" y=\"79\"/>"
    done
    echo '</svg>'
} > "$tmp/box.svg"

"$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
    --disable-background-networking --force-color-profile=srgb --default-background-color=00000000 \
    --window-size=108,82 --force-device-scale-factor=6 \
    --screenshot="$tmp/CozyBox.png" "file://$tmp/box.svg" 2>/dev/null

if [[ "${1-}" == --check ]]; then
    python3 ../../scripts/art/png.py same CozyBox.png "$tmp/CozyBox.png"
else
    cp "$tmp/CozyBox.png" CozyBox.png
fi
