#!/bin/bash
# Runs package-windows.ps1 in a throwaway repository, with stand-ins for cargo and the Windows SDK.
# It checks what ends up in the package and what a Store package refuses. Needs PowerShell (pwsh).
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/mistle-msix.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
export POWERSHELL_TELEMETRY_OPTOUT=1
fail() { echo "FAIL: $*" >&2; exit 1; }

mkdir -p "$tmp"/{bin,scripts,packaging,crates/home-win,assets/art/ui,target/windows-wallpapers}
cp "$repo/scripts/package-windows.ps1" "$tmp/scripts/"
cp -R "$repo/packaging/windows" "$tmp/packaging/"
cp -R "$repo/crates/home-win/ui" "$tmp/crates/home-win/"
cp -R "$repo/assets/art/ui/"{icons,png} "$tmp/assets/art/ui/"
cp "$repo/assets/art/"{tokens.json,Tree.png,Gifts.png,Snowman.png,flakes.svg,flakes.json} "$tmp/assets/art/"
cp "$repo/LICENSE" "$repo/THIRD-PARTY-NOTICES.txt" "$tmp/"
cp "$repo/assets/LICENSE.md" "$tmp/assets/"
schedule() { echo "$1" > "$tmp/target/windows-wallpapers/fjord-1x1.json"; }
schedule '{"width":1,"frames":[{"file":"day.jpg","from":"06:00"}]}'
echo jpg > "$tmp/target/windows-wallpapers/day.jpg"

stub() { printf '#!/bin/bash\nset -e\n%s\n' "$2" > "$tmp/bin/$1"; chmod +x "$tmp/bin/$1"; }
export CARGO_TARGET_DIR="$tmp/build cache"
stub cargo 'dir="$CARGO_TARGET_DIR/${@: -1}/release"; mkdir -p "$dir"; echo agent > "$dir/agent.exe"; echo home > "$dir/home-win.exe"'
stub makepri.exe 'if [[ "$1" == createconfig ]]; then echo "<resources><packaging/></resources>" > "$3"; else echo pri > "$9"; fi'
# A package is a folder here, and a bundle is a folder of packages.
stub makeappx.exe 'cp -R "$3" "$5"'

package() { (cd "$tmp" && PATH="$tmp/bin:$PATH" pwsh -NoProfile -File scripts/package-windows.ps1 "$@") > "$tmp/log" 2>&1; }
refuses() { # <reason> <arguments>
    local reason=$1; shift
    if package "$@"; then fail "packed with $*"; fi
    grep -q "$reason" "$tmp/log" || { cat "$tmp/log" >&2; fail "$* did not say: $reason"; }
    [[ ! -e "$tmp/target/msix" ]] || fail "$* left files behind"
}
version() { printf '[workspace.package]\nversion = "%s"\n' "$1" > "$tmp/Cargo.toml"; }
holds() { grep -qF "$2" "$1/AppxManifest.xml" || fail "$1 lacks $2"; }

version 1.2.3
refuses "Missing the cat" -Store
mkdir "$tmp/assets/art/cat-3d"
echo MCAT3D19 > "$tmp/assets/art/cat-3d/kiri.mcat"
refuses "expected MCAT3D20" -Store
echo MCAT3D20 > "$tmp/assets/art/cat-3d/kiri.mcat"
for argument in -NoWallpapers -SelfSign "-Version 2.0.0.0" "-TargetArch x64" "-IdentityName Other"; do
    refuses "Cannot combine -Store" -Store $argument
done
version 0.1.0
refuses "refuses versions below 1.0.0" -Store

# PowerShell reads all of these, but Mistle doesn't.
good=$(cat "$tmp/target/windows-wallpapers/fjord-1x1.json")
frames='[{"file":"day.jpg","from":"06:00"}]'
for bad in '{"frames":{"file":"day.jpg","from":"06:00"}}' "{\"Frames\":$frames}" "[{\"frames\":$frames}]"; do
    schedule "$bad"
    refuses "missing a 'frames' array"
done
for width in '"1"' '[1]'; do
    schedule "{\"width\":$width,\"frames\":$frames}"
    refuses "width that is not a positive whole number"
done
schedule '{"frames":[{"File":"day.jpg","from":"06:00"}]}'
refuses "missing 'file' or 'from'"
schedule '{"frames":[{"file":"day.jpg","from":"06:00\n"}]}'
refuses "invalid time"
json="$tmp/target/windows-wallpapers/fjord-1x1.json"
{ printf '\377\376'; printf '%s' "$good" | iconv -f UTF-8 -t UTF-16LE; } > "$json"
refuses "Failed to parse"
{ printf '\357\273\277'; printf '%s' "$good"; } > "$json"
refuses "Failed to parse"
schedule "$good"

version 1.2.3
for target in x86_64-pc-windows-msvc aarch64-pc-windows-msvc; do
    dir="$tmp/target/$target/release"
    mkdir -p "$dir"
    echo stale > "$dir/agent.exe"
    echo stale > "$dir/home-win.exe"
done
package -Store || { cat "$tmp/log" >&2; fail "the Store package"; }
for arch in x64 arm64; do
    msix="$tmp/target/msix/Mistle_1.2.3.0_x64_arm64.msixbundle/Mistle_1.2.3.0_$arch.msix"
    holds "$msix" 'Name="EfeKoca.Mistle"'
    holds "$msix" 'Publisher="CN=EB05CDF7-86FD-4F5D-9537-E97124C23461"'
    holds "$msix" '<PublisherDisplayName>Efe Koca</PublisherDisplayName>'
    holds "$msix" 'Version="1.2.3.0"'
    holds "$msix" "ProcessorArchitecture=\"$arch\""
    grep -qx agent "$msix/Mistle.exe" || fail "$arch packaged a stale agent"
    grep -qx home "$msix/Helpers/Home.exe" || fail "$arch packaged a stale Home"
    for file in Helpers/Home/ui/index.html Cat3D/kiri.mcat Wallpapers/day.jpg LICENSE; do
        [[ -s "$msix/$file" ]] || fail "$arch lacks $file"
    done
done

rm -r "$tmp/target/msix"
version 0.0.0
package || { cat "$tmp/log" >&2; fail "a test package"; }
holds "$tmp/target/msix/Mistle_0.1.0.0_x64_arm64.msixbundle/Mistle_0.1.0.0_x64.msix" 'Name="Mistle.Dev"'
echo "Verified the Windows package and what the Store package refuses."
