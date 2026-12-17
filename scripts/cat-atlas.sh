#!/bin/bash
# Pass a new art directory to import the pair and rebake every coat together.
set -euo pipefail
art=$(cd "$(dirname "$0")/../assets/art" && pwd)
src=${1:-$art}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}
profiles=/System/Library/ColorSync/Profiles
parts="$tmp/cat-parts.json"
jq 'del(.faceSources, .facings.left.faceSources)' "$src/cat-parts.json" > "$parts"
sed 's/[[:blank:]]*$//' "$src/cat.svg" > "$tmp/cat.svg"
xmllint --noout "$tmp/cat.svg"
read -r width height < <(jq -r '.atlas.sizePt | @tsv' "$parts")
for coat in ginger grey black white; do
    {
        echo "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"$width\" height=\"$height\" viewBox=\"0 0 $width $height\">"
        sed '1d;$d' "$tmp/cat.svg"
        jq -r --arg coat "$coat" '
            .coats[$coat].style as $style | .paint.resolved.winter as $paint |
            .atlas | .tileOrder[] as $id | .boxes[$id] as [$x,$y,$w,$h] |
            "<use href=\"#\($id)\" x=\"\($x)\" y=\"\($y)\" width=\"\($w)\" height=\"\($h)\" color=\"\($paint.color)\" fill=\"\($paint.fill)\" style=\"\($style)\"/>"
        ' "$parts"
        echo '</svg>'
    } > "$tmp/tiles.svg"
    "$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
        --disable-background-networking --force-color-profile=srgb --default-background-color=00000000 \
        --window-size="$width,$height" --force-device-scale-factor=3 --screenshot="$tmp/tiles.png" "file://$tmp/tiles.svg"
    sips --embedProfileIfNone "$profiles/sRGB Profile.icc" "$tmp/tiles.png" >/dev/null
    sips --matchTo "$profiles/Display P3.icc" "$tmp/tiles.png" --out "$tmp/Cat-$coat.png" >/dev/null
done
swift "$art/../../scripts/cat-pixels.swift" "$tmp" "$tmp"
cp "$parts" "$tmp/cat.svg" "$tmp"/Cat-*.png "$art/"
