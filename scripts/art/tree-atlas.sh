#!/bin/bash
# Rebuild the shared 3x sprite sheet only when the original vector art changes.
# Chrome is an offline SVG rasterizer here, not a dependency of the app or its build.
set -euo pipefail
cd "$(dirname "$0")/../../assets/art"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}
{
    echo '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="244" viewBox="0 0 400 244">'
    echo '<defs>'
    sed -e '1d;$d' -e 's/id="light-path" visibility="hidden"/id="light-path"/' tree.svg
    sed '1d;$d' ornaments.svg
    sed '1d;$d' ornament-branches.svg
    sed '1d;$d' bulbs.svg
    sed '1d;$d' gifts.svg
    echo '</defs>'
    echo '<use href="#tree" x="1" y="1"/><use href="#tree" x="133" y="1"/><use href="#snow" x="133" y="1"/>'
    echo '<use href="#light-path" x="265" y="1" stroke="#073749" stroke-opacity=".42" stroke-width="1" stroke-linecap="round"/>'
    # The wire ends at y=161. Pack the closed gifts below it, sharing one baseline.
    echo '<g transform="translate(265 163)">
        <use href="#gift-2" x="2" width="28" height="40"/>
        <use href="#gift-3" x="14" y="10" width="40" height="30"/>
        <use href="#gift-1" x="95" y="6" width="34" height="34"/>
    </g>'
    sed '1s/<svg /<svg x="200" y="204" /' topper.svg
    x=1
    for shape in round drop gem; do
        for color in ruby sapphire gold silver; do
            printf '<use href="#ornament-%s-%s" x="%d" y="204" width="14" height="17"/>\n' "$shape" "$color" "$x"
            # Recessed branches carry smaller ornaments. Rasterise at the final
            # scale so the 1x path can still average an exact 3x3 texel block.
            printf '<use href="#ornament-%s-%s" transform="translate(%d 235) scale(.8) translate(-7 -10)" width="14" height="17"/>\n' \
                "$shape" "$color" "$((x+199))"
            x=$((x+16))
        done
    done
    for ((i=0; i<13; i++)); do
        printf '<use href="#sprig-%d" x="%d" y="%d" width="14" height="8"/>\n' \
            "$i" "$((230 + 16*(i%7)))" "$((204 + 10*(i/7)))"
    done
    for state in steady on; do
        x=1
        if [[ $state == on ]]; then x=101; fi
        for color in warm ruby sapphire gold mint; do
            printf '<use href="#bulb-%s-%s" x="%d" y="225" width="16" height="16"/>\n' "$color" "$state" "$x"
            x=$((x+18))
        done
    done
    echo '</svg>'
} > "$tmp/tree.svg"
"$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
    --disable-background-networking --force-color-profile=srgb --default-background-color=00000000 \
    --window-size=400,244 --force-device-scale-factor=3 --screenshot="$tmp/Tree.png" "file://$tmp/tree.svg"
swift ../../scripts/art/tree-pixels.swift "$tmp/Tree.png" "$tmp/tree.bgra"
cp "$tmp/Tree.png" Tree.png
