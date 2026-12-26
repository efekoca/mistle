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
echo '{"frames":[{"file":"day.jpg","from":"06:00"}]}' > "$tmp/target/windows-wallpapers/fjord-1x1.json"
echo jpg > "$tmp/target/windows-wallpapers/day.jpg"

stub() { printf '#!/bin/bash\nset -e\n%s\n' "$2" > "$tmp/bin/$1"; chmod +x "$tmp/bin/$1"; }
stub cargo 'dir="target/${@: -1}/release"; mkdir -p "$dir"; echo agent > "$dir/agent.exe"; echo home > "$dir/home-win.exe"'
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
refuses "Missing 3D cat assets" -Store
mkdir "$tmp/assets/art/cat-3d"
for coat in ginger grey black white; do echo MCAT3D16 > "$tmp/assets/art/cat-3d/$coat.mcat"; done
for argument in -NoWallpapers -SelfSign "-Version 2.0.0.0" "-TargetArch x64" "-IdentityName Other"; do
    refuses "Cannot combine -Store" -Store $argument
done
version 0.1.0
refuses "refuses versions below 1.0.0" -Store

version 1.2.3
package -Store || { cat "$tmp/log" >&2; fail "the Store package"; }
for arch in x64 arm64; do
    msix="$tmp/target/msix/Mistle_1.2.3.0_x64_arm64.msixbundle/Mistle_1.2.3.0_$arch.msix"
    holds "$msix" 'Name="EfeKoca.Mistle"'
    holds "$msix" 'Publisher="CN=EB05CDF7-86FD-4F5D-9537-E97124C23461"'
    holds "$msix" '<PublisherDisplayName>Efe Koca</PublisherDisplayName>'
    holds "$msix" 'Version="1.2.3.0"'
    holds "$msix" "ProcessorArchitecture=\"$arch\""
    for file in Mistle.exe Helpers/Home.exe Helpers/Home/ui/index.html Cat3D/white.mcat Wallpapers/day.jpg LICENSE; do
        [[ -s "$msix/$file" ]] || fail "$arch lacks $file"
    done
done

rm -r "$tmp/target/msix"
version 0.0.0
package || { cat "$tmp/log" >&2; fail "a test package"; }
holds "$tmp/target/msix/Mistle_0.1.0.0_x64_arm64.msixbundle/Mistle_0.1.0.0_x64.msix" 'Name="Mistle.Dev"'
echo "Verified the Windows package and what the Store package refuses."
