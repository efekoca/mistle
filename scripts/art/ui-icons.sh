#!/bin/bash
# Offline only. The app builds consume the checked-in PNGs.
set -euo pipefail
cd "$(dirname "$0")/../../assets/art"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}
mkdir -p ui/png
render() { # source.svg name width height
    local src=$1
    [[ $src = /* ]] || src=$PWD/$src
    for scale in 1 2 3; do
        "$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
            --disable-background-networking --force-color-profile=srgb --default-background-color=00000000 \
            --window-size="$3,$4" --force-device-scale-factor=$scale \
            --screenshot="ui/png/$2@${scale}x.png" "file://$src" 2>/dev/null
    done
}
for icon in ui/icons/*.svg; do
    size=$(sed -n 's/^<svg[^>]* width="\([0-9.]*\)" height="\([0-9.]*\)".*/\1 \2/p' "$icon")
    render "$icon" "$(basename "$icon" .svg)" $size
done
# The mark is drawn at 88 pt in the panel header; Home scales the same image down.
for look in light dark; do
    sed 's/width="1024" height="1024"/width="88" height="88"/' "brand/icons/winter/mark-on-$look.svg" > "$tmp/eolin-on-$look.svg"
    render "$tmp/eolin-on-$look.svg" "eolin-on-$look" 88 88
done
