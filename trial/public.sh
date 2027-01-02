#!/bin/bash
# public.sh <folder>: the files of the latest release, downloaded as anyone would and checked against SHA256SUMS.
mkdir -p "$1" 2>/dev/null; cd "$1"; m=$(uname -m); [ $m = aarch64 ] && d=arm64 || d=amd64; F=https://github.com/efekoca/mistle/releases/latest/download
curl -fsSL --retry 3 -O $F/mistle_$d.deb -O $F/Mistle-$m.AppImage -O $F/SHA256SUMS && sha256sum --ignore-missing -c SHA256SUMS && chmod +x *.AppImage
