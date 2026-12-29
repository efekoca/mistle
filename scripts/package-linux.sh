#!/bin/bash
# Packs what scripts/stage-linux.sh laid out into an AppImage and a .deb.
# Usage: scripts/package-linux.sh <stage> <out>
# Runs on Debian 12, the oldest system the packages are for. Needs curl, dpkg-dev and squashfs-tools.
set -euo pipefail
[[ $# == 2 && -x "$1/bin/mistle" ]] || { echo "Usage: scripts/package-linux.sh <stage> <out>" >&2; exit 1; }
stage=$(cd "$1" && pwd)
out=$(mkdir -p "$2" && cd "$2" && pwd)
cd "$(dirname "$0")/.."

id=app.getmistle.mistle
version=$("$stage/bin/mistle" --version | cut -d' ' -f2)
machine=$(uname -m) arch=$(dpkg --print-architecture)
case $machine in
    x86_64) runtime=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    aarch64) runtime=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
    *) echo "No AppImage runtime is chosen for $machine." >&2; exit 1 ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The AppImage: a runtime that mounts the file system behind it and starts AppRun there.
app=$work/app
mkdir "$app"
cp -a "$stage" "$app/usr"
ln -s usr/bin/mistle "$app/AppRun"
cp "$stage/share/applications/$id.desktop" "$stage/share/icons/hicolor/256x256/apps/$id.png" "$app"
ln -s "$id.png" "$app/.DirIcon"
curl -fsSL -o "$work/runtime" \
    "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$machine"
echo "$runtime  $work/runtime" | sha256sum --check --quiet
# What seldom changes comes first, where the next version has it too: an update gets only the
# blocks that differ, from the list beside the image. update/patch.rs has the same size for them.
printf 'usr/share/mistle/%s\n' 'cat-3d 300' 'wallpapers 200' 'art 100' > "$work/order"
(cd "$app" && mksquashfs . "$work/files" -quiet -no-progress -root-owned -noappend \
    -sort "$work/order" -mkfs-time 0 -all-time 0 -comp zstd -Xcompression-level 19)
image=$out/Mistle-$machine.AppImage
cat "$work/runtime" "$work/files" > "$image"
chmod 755 "$image"
split --bytes=262144 --filter=sha256sum "$image" | cut -c1-64 > "$image.blocks"

# The .deb, with a word for Mistle that it came from us and new versions do too.
root=$work/deb
mkdir -p "$root/DEBIAN" "$work/source/debian"
cp -a "$stage" "$root/usr"
echo deb > "$root/usr/share/mistle/package"
printf 'Source: mistle\n\nPackage: mistle\nArchitecture: any\n' > "$work/source/debian/control"
needs=$(cd "$work/source" && dpkg-shlibdeps -O "$root/usr/bin/mistle" "$root/usr/bin/mistle-home" |
    sed -n 's/^shlibs:Depends=//p')
[[ $needs == *webengine* ]] || { echo "The window's libraries are missing: $needs" >&2; exit 1; }
# Vulkan, Wayland and the sound server's library are opened by name, where nothing can find them.
cat > "$root/DEBIAN/control" <<CONTROL
Package: mistle
Version: $version
Architecture: $arch
Maintainer: Efe Koca <efekoca@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $needs, libvulkan1, libwayland-client0
Recommends: mesa-vulkan-drivers | vulkan-icd, curl | wget, libpulse0, xdg-utils
Suggests: plasma-desktop | gnome-shell
Section: x11
Priority: optional
Homepage: https://getmistle.app
Description: Snow for your desktop
 Snow falls over your desktop and settles on your windows, the panel and the
 bottom of the screen. Roll snowballs, build snowmen, decorate a tree, and
 watch a cat play with them. Clicks go straight through.
 .
 Mistle needs KDE Plasma 6.3 or GNOME 43 or later on Wayland, and a graphics
 driver with Vulkan.
CONTROL
(cd "$root" && find usr -type f -printf '%P\0' | sort -z | sed -z 's|^|usr/|' | xargs -0 md5sum) > "$root/DEBIAN/md5sums"
chmod -R u+rwX,go+rX,go-w "$root"
dpkg-deb --root-owner-group -Zzstd --build "$root" "$out/mistle_$arch.deb"

ls -l "$out"
