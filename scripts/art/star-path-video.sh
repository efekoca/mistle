#!/bin/bash
# Record two successive offscreen Metal events on one undisturbed Dock surface.
set -euo pipefail
if [[ $# -ne 1 || -z $1 ]]; then
    echo "Usage: scripts/art/star-path-video.sh <empty-output-directory>" >&2
    exit 1
fi
for tool in cargo swift ffmpeg ffprobe; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
out=$1
[[ $out = /* ]] || out="$PWD/$out"
mkdir -p "$out"
shopt -s dotglob nullglob
entries=("$out"/*)
if (( ${#entries[@]} )); then
    echo "Output directory must be empty: $out" >&2
    exit 1
fi
cd "$(dirname "$0")/../.."
work=$(mktemp -d "$out/.star-path.XXXXXX")
trap 'rm -rf "$work"' EXIT
movie="$work/star-path.mp4"
# Raw BGRA carries no profile. Tag the frames themselves for both H.264 and MP4.
p3='setparams=color_primaries=smpte432:color_trc=iec61966-2-1:colorspace=bt709'

# Descriptor 3 carries only BGRA pixels. No raw frame files are needed.
CARGO_NET_OFFLINE=true MISTLE_STAR_PATH_COUNT="$work/frames" \
    cargo test --locked -p platform-mac --lib render::visitor_pass::star_path::record \
        -- --ignored --exact --nocapture 3>&1 1>&2 |
    swift scripts/art/star-path-video.swift assets/art/wallpapers/winter/pine-valley/16x10.heic |
    ffmpeg -nostdin -n -v error -f rawvideo -pix_fmt bgra -s 1200x432 -r 60 -i pipe:0 \
        -vf "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,$p3" \
        -an -c:v libx264 -crf 13 -preset fast -threads 5 -g 60 \
        -movflags +faststart+write_colr "$movie"

frames=$(<"$work/frames")
stream=$(ffprobe -v error -select_streams v:0 -count_frames -of csv=p=0 \
    -show_entries stream=width,height,color_space,color_transfer,color_primaries,avg_frame_rate,nb_read_frames \
    "$movie")
if [[ $stream != "1200,432,bt709,iec61966-2-1,smpte432,60/1,$frames" ]]; then
    echo "Unexpected stream for $frames Metal frames: $stream" >&2
    exit 1
fi
ln "$movie" "$out/"
echo "$out/star-path.mp4"
