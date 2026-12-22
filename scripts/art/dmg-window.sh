#!/bin/bash
# Draws packaging/mac/window.tiff from window.svg and writes the Finder layout (DS_Store) that
# goes with it. Run it after changing the picture, the icon positions or the volume's name.
# Needs Chrome and Python with the ds_store and mac_alias packages.
set -euo pipefail
cd "$(dirname "$0")/../../packaging/mac"
tmp=$(mktemp -d)
volume=
cleanup() {
    if [[ -n "$volume" ]]; then hdiutil detach -quiet "$volume" || true; fi
    rm -rf "$tmp"
}
trap cleanup EXIT
chrome=${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}

for scale in 1 2; do
    "$chrome" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$tmp/profile" \
        --disable-background-networking --force-color-profile=srgb \
        --window-size=660,420 --force-device-scale-factor=$scale \
        --screenshot="$tmp/window@$scale.png" "file://$PWD/window.svg" 2>/dev/null
    sips -s dpiWidth $((72 * scale)) -s dpiHeight $((72 * scale)) "$tmp/window@$scale.png" >/dev/null
    sips -s format tiff -s formatOptions lzw "$tmp/window@$scale.png" --out "$tmp/window@$scale.tiff" >/dev/null
done
tiffutil -cat "$tmp/window@1.tiff" "$tmp/window@2.tiff" -out window.tiff

# Finder finds the picture through an alias, so it has to be made on a volume of the same name.
mkdir -p "$tmp/root/.background" "$tmp/root/Mistle.app"
cp window.tiff "$tmp/root/.background/"
ln -s /Applications "$tmp/root/Applications"
hdiutil create -quiet -volname Mistle -srcfolder "$tmp/root" -format UDRW "$tmp/window.dmg"
volume=$(hdiutil attach -nobrowse -noautoopen "$tmp/window.dmg" 2>/dev/null | sed -n 's|.*\(/Volumes/.*\)|\1|p')
[[ "$volume" == /Volumes/Mistle ]] || { echo "Eject the other Mistle disk image first." >&2; exit 1; }

"${PYTHON:-python3}" - "$volume" <<'EOF'
import sys

from ds_store import DSStore
from mac_alias import Alias

volume = sys.argv[1]
view = {
    "viewOptionsVersion": 1,
    "arrangeBy": "none",
    "backgroundType": 2,
    "backgroundImageAlias": Alias.for_file(f"{volume}/.background/window.tiff").to_bytes(),
    "backgroundColorRed": 1.0,
    "backgroundColorGreen": 1.0,
    "backgroundColorBlue": 1.0,
    "gridOffsetX": 0.0,
    "gridOffsetY": 0.0,
    "gridSpacing": 100.0,
    "iconSize": 128.0,
    "textSize": 13.0,
    "labelOnBottom": True,
    "showIconPreview": False,
    "showItemInfo": False,
}
window = {
    "ContainerShowSidebar": False,
    "ShowPathbar": False,
    "ShowSidebar": False,
    "ShowStatusBar": False,
    "ShowTabView": False,
    "ShowToolbar": False,
    # The title bar takes 28 of the height.
    "WindowBounds": "{{200, 160}, {660, 448}}",
}
with DSStore.open(f"{volume}/.DS_Store", "w+") as store:
    store["."]["vSrn"] = ("long", 1)
    store["."]["bwsp"] = window
    store["."]["icvp"] = view
    store["Mistle.app"]["Iloc"] = (180, 205)
    store["Applications"]["Iloc"] = (480, 205)
EOF
cp "$volume/.DS_Store" DS_Store
