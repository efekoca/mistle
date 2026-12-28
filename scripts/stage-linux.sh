#!/bin/bash
# Lays the built programs and everything they need out under <prefix>, as every Linux package has it.
# Usage: scripts/stage-linux.sh <prefix>
# Needs `cargo build --release -p agent -p home-linux` first, and rsvg-convert.
# CAT3D=<folder> takes Kiri's frames from there (default: assets/art/cat-3d, if it exists).
# WALLPAPERS=<folder> takes the wallpapers from there (default: target/windows-wallpapers, if it
# exists), where scripts/export-windows-wallpapers.sh puts them on a Mac.
set -euo pipefail
[[ $# == 1 ]] || { echo "Usage: scripts/stage-linux.sh <prefix>" >&2; exit 1; }
prefix=$(mkdir -p "$1" && cd "$1" && pwd)
cd "$(dirname "$0")/.."

built=${CARGO_TARGET_DIR:-target}/release
id=app.getmistle.mistle
share=$prefix/share/mistle

install -D -m 755 "$built/agent" "$prefix/bin/mistle"
install -D -m 755 "$built/home-linux" "$prefix/bin/mistle-home"
install -D -m 644 -t "$prefix/share/applications" "packaging/linux/$id.desktop"

svg=assets/art/brand/icons/winter/AppIcon.svg
for size in 16 24 32 48 64 128 256 512; do
    icons=$prefix/share/icons/hicolor/${size}x$size/apps
    mkdir -p "$icons"
    rsvg-convert -w $size -h $size "$svg" -o "$icons/$id.png"
done

art=assets/art
install -D -m 644 -t "$share/art" $art/{tokens.json,Tree.png,Gifts.png,Snowman.png,flakes.svg,flakes.json}
install -D -m 644 -t "$share/art/ui/icons" $art/ui/icons/*.svg
install -D -m 644 -t "$share/art/ui/png" $art/ui/png/eolin*.png

cat3d=${CAT3D:-$art/cat-3d}
if [[ -d $cat3d ]]; then
    signature=$(sed -n 's/.*SIGNATURE.*b"\(MCAT3D[0-9]*\)".*/\1/p' crates/effects-render/src/cat/frames.rs)
    for coat in ginger grey black white; do
        [[ "$(head -c 8 "$cat3d/$coat.mcat")" == "$signature" ]] ||
            { echo "Invalid cat capture: $cat3d/$coat.mcat" >&2; exit 1; }
        install -D -m 644 -t "$share/cat-3d" "$cat3d/$coat.mcat"
    done
else
    echo "No frames in $cat3d: Kiri stays away." >&2
fi

wallpapers=${WALLPAPERS:-target/windows-wallpapers}
if [[ -d $wallpapers ]]; then
    install -D -m 644 -t "$share/wallpapers" "$wallpapers"/*.{json,jpg}
else
    echo "No pictures in $wallpapers: there is no Winter Wallpaper." >&2
fi

doc=$prefix/share/doc/mistle
install -D -m 644 -t "$doc" THIRD-PARTY-NOTICES.txt
install -m 644 LICENSE "$doc/copyright"
install -m 644 assets/LICENSE.md "$doc/Art-LICENSE.md"
