#!/bin/bash
# Offline render through the application's macOS visitor pipeline.
set -euo pipefail
cd "$(dirname "$0")"
clip="${1:-rest}"
case "$clip" in
    rest) name=Mistle-Metal ;;
    walk) name=Yuruyus-Metal ;;
    play) name=Kartopu-Metal ;;
    *) echo 'npm run metal -- rest|walk|play' >&2; exit 2 ;;
esac
out="${OUT:-out}"
mkdir -p "$out"
dir="$(mktemp -d "${TMPDIR:-/tmp}/mistle-metal.XXXXXXXX")"
cleanup() {
    rm -f "$dir/kitten.rgba" "$dir/kitten.rgba.json" "$dir/overlay.bgra" "$dir/pine.png" "$dir/clip.mp4"
    rmdir "$dir"
}
trap cleanup EXIT
node export-frames.mjs "$clip" "$dir/kitten.rgba"
frames=$(( $(stat -f %z "$dir/kitten.rgba") / (576*160*4) ))
MISTLE_3D_RGBA="$dir/kitten.rgba" MISTLE_3D_PAWS="$dir/kitten.rgba.json" MISTLE_3D_BGRA="$dir/overlay.bgra" \
  cargo test --locked -p platform-mac --lib render::visitor_pass::cat::three::record -- --exact
test "$(stat -f %z "$dir/overlay.bgra")" -eq "$((frames*1152*648*4))"
sips --matchTo "/System/Library/ColorSync/Profiles/Display P3.icc" -s format png \
  ../../assets/art/wallpapers/winter/pine-valley/preview-night.jpg --out "$dir/pine.png" >/dev/null
ffmpeg -v error -nostdin -n -loop 1 -framerate 60 -i "$dir/pine.png" \
  -f rawvideo -pix_fmt bgra -s 1152x648 -r 60 -i "$dir/overlay.bgra" \
  -filter_complex '[0:v]scale=1152:648:flags=lanczos,format=rgba[bg];[bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p[out]' \
  -map '[out]' -an -c:v libx264 -crf 12 -preset fast -g "$frames" -sc_threshold 0 -pix_fmt yuv420p -movflags +faststart \
  -color_primaries smpte432 -color_trc iec61966-2-1 -colorspace bt709 "$dir/clip.mp4"
test "$(ffprobe -v error -select_streams v:0 -show_entries stream=nb_frames -of csv=p=0 "$dir/clip.mp4")" -eq "$frames"
mv "$dir/clip.mp4" "$out/$name.mp4"
echo "$out/$name.mp4"
