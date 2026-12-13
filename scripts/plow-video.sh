#!/bin/bash
# Capture the real Metal pass offscreen. No desktop recording or profile changes.
set -euo pipefail
for tool in cargo ffmpeg ffprobe; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
cd "$(dirname "$0")/.."
mkdir -p target/review
out=$(mktemp -d "$PWD/target/review/plow-video.XXXXXX")
frames="$out/scene.bgra"
trap 'rm -f "$frames"' EXIT
MISTLE_PLOW_FRAMES="$frames" cargo test -p platform-mac --lib render::plow_pass::
[[ $(wc -c <"$frames") -eq $((1200 * 288 * 4 * 400)) ]]

# 120 pt/s at 2x and 60 fps gives four pixels per frame. Follow the cutting
# edge, stopping the camera at both ends. Both videos use all 400 frames.
encode=(-an -c:v libx264 -crf 12 -preset fast -pix_fmt yuv420p -movflags +faststart)
ffmpeg -v error -nostdin -loop 1 -framerate 60 \
    -i assets/art/wallpapers/winter/pine-valley/preview-night.jpg \
    -f rawvideo -pix_fmt bgra -s 1200x288 -r 60 -i "$frames" \
    -filter_complex "
        [0:v]crop=1600:384:0:440,scale=1200:288,format=rgba[bg];
        [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb,split[wide][source];
        [source]crop=384:216:'clip(4*(n+1)-170,0,816)':72,
            scale=768:432:flags=lanczos,setpts=N/(30*TB)[close]" \
    -map '[wide]' "${encode[@]}" "$out/plow-60fps.mp4" \
    -map '[close]' -r 30 "${encode[@]}" "$out/plow-close.mp4"
for clip in "$out"/*.mp4; do
    [[ $(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames \
        -of csv=p=0 "$clip") == 400 ]]
    echo "$clip"
done
