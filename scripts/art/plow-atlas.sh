#!/bin/bash
# Offline only. The app build consumes the checked-in 3× sheet.
set -euo pipefail
cd "$(dirname "$0")/../../assets/art"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}
ruby=$(plutil -extract themes.winter.ruby.hex raw -o - tokens.json)
gold=$(plutil -extract themes.winter.gold.hex raw -o - tokens.json)
{
    echo '<svg xmlns="http://www.w3.org/2000/svg" width="220" height="103" viewBox="0 0 220 103">'
    sed '1d;$d' plow.svg
    # Two points between adjacent tiles keep the linear filter inside clear gutters.
    printf '<use href="#plow-body" x="1" y="1" width="120" height="59" color="%s" fill="%s"/>\n' "$ruby" "$gold"
    echo '<use href="#plow-snow" x="1" y="62" width="94" height="17"/>'
    printf '<use href="#plow-blade" x="97" y="62" width="50" height="40" color="%s" fill="%s"/>\n' "$ruby" "$gold"
    echo '<use href="#plow-wheel-rotor" x="149" y="62" width="34" height="34"/>'
    echo '<use href="#plow-wheel-shade" x="185" y="62" width="34" height="34"/>'
    x=123
    for state in off on steady; do
        printf '<use href="#plow-beacon-%s" x="%d" y="1" width="28" height="28"/>\n' "$state" "$x"
        printf '<use href="#plow-headlight-%s" x="%d" y="31" width="28" height="26"/>\n' "$state" "$x"
        x=$((x+30))
    done
    echo '</svg>'
} > "$tmp/plow.svg"
"$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
    --disable-background-networking --force-color-profile=srgb --default-background-color=00000000 \
    --window-size=220,103 --force-device-scale-factor=3 --screenshot="$tmp/Plow.png" "file://$tmp/plow.svg"
swift ../../scripts/art/plow-pixels.swift "$tmp/Plow.png" "$tmp/plow.bgra"
cp "$tmp/Plow.png" Plow.png
