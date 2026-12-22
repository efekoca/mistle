#!/bin/bash
# Generates Microsoft Store MSIX logo assets in packaging/windows/Assets/ from the app icon PNG.
# ICON_SEASON selects the icon set (default: winter), matching scripts/bundle.sh.
set -euo pipefail

cd "$(dirname "$0")/../.."

season=${ICON_SEASON-winter}
case "$season" in
    spring|summer|autumn|winter) ;;
    *)
        echo "Invalid ICON_SEASON '$season'. Expected spring, summer, autumn or winter." >&2
        exit 1
        ;;
esac

src="assets/art/brand/icons/$season/app-1024.png"
if [[ ! -f "$src" ]]; then
    echo "Missing source app icon: $src" >&2
    exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Trim the 56 px macOS HIG transparent outer margin on all four sides of the 1024x1024
# source (non-transparent content spans (56, 56)..(967, 967) = 912x912) so Windows 11
# taskbar and titlebar icons are full-bleed instead of double-padded.
cropped="$tmp/app-912.png"
sips -c 912 912 "$src" --out "$cropped" >/dev/null

out="packaging/windows/Assets"
rm -rf "$out"
mkdir -p "$out"

resize() { # <filename> <pixels>
    sips -z "$2" "$2" "$cropped" --out "$out/$1" >/dev/null
}

# Store logo (base 50x50)
resize StoreLogo.scale-100.png 50
resize StoreLogo.scale-125.png 63
resize StoreLogo.scale-150.png 75
resize StoreLogo.scale-200.png 100
resize StoreLogo.scale-400.png 200

# App list / taskbar / search icon (base 44x44)
resize Square44x44Logo.scale-100.png 44
resize Square44x44Logo.scale-125.png 55
resize Square44x44Logo.scale-150.png 66
resize Square44x44Logo.scale-200.png 88
resize Square44x44Logo.scale-400.png 176

# Exact-size and unplated variants so Windows does not draw a solid plate behind the icon.
for px in 16 24 32 48 256; do
    resize "Square44x44Logo.targetsize-${px}.png" "$px"
    resize "Square44x44Logo.targetsize-${px}_altform-unplated.png" "$px"
    resize "Square44x44Logo.targetsize-${px}_altform-lightunplated.png" "$px"
done

# Small Start tile (base 71x71)
resize Square71x71Logo.scale-100.png 71
resize Square71x71Logo.scale-125.png 89
resize Square71x71Logo.scale-150.png 107
resize Square71x71Logo.scale-200.png 142
resize Square71x71Logo.scale-400.png 284

# Medium Start tile (base 150x150)
resize Square150x150Logo.scale-100.png 150
resize Square150x150Logo.scale-125.png 188
resize Square150x150Logo.scale-150.png 225
resize Square150x150Logo.scale-200.png 300
resize Square150x150Logo.scale-400.png 600

echo "Generated $(ls -1 "$out"/*.png | wc -l | tr -d ' ') PNGs in $out from $src"
