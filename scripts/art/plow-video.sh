#!/bin/bash
# Capture the real Metal pass offscreen, with an optional window above the Dock.
set -euo pipefail
if [[ $# -gt 1 || ($# -eq 1 && "$1" != --dock && "$1" != --window) ]]; then
    echo "Usage: scripts/art/plow-video.sh [--dock | --window]" >&2
    exit 1
fi
for tool in cargo ffmpeg ffprobe; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
cd "$(dirname "$0")/../.."
mkdir -p target/review
out=$(mktemp -d "$PWD/target/review/plow-video.XXXXXX")
verify() {
    local frames
    frames=$(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames \
        -of default=nw=1:nk=1 "$1")
    [[ $frames == "$2" ]] || { echo "$1: expected $2 frames, got $frames" >&2; exit 1; }
    echo "$1"
}
# Keep test output on stderr and stream the raw pixels through descriptor 3.
if [[ $# -eq 1 ]]; then
    command -v swift >/dev/null || { echo "Missing swift" >&2; exit 1; }
    bg="$out/pine.png"
    trap 'rm -f "$bg"' EXIT
    if [[ $1 == --window ]]; then
        export MISTLE_DOCK_WINDOW=1
    fi
    swift scripts/art/visitor-dock.swift assets/art/wallpapers/winter/pine-valley/16x10.heic "$bg"
    encode=(-an -c:v libx264 -crf 13 -preset fast -pix_fmt yuv420p -movflags +faststart
        -color_primaries smpte432 -color_trc iec61966-2-1 -colorspace bt709)
    convert='out_color_matrix=bt709:out_range=tv,format=yuv420p'
    # Hold the camera still at each end for four seconds to include
    # both the opening and the closing of the firs. Keep every 60 Hz frame.
    MISTLE_PLOW_DOCK_FRAMES=/dev/fd/3 cargo test --locked -p platform-mac --lib \
        render::plow_pass::dock_pass_clears_the_snow_at_both_ends \
        -- --exact 3>&1 1>&2 |
        ffmpeg -v error -nostdin -loop 1 -framerate 60 -i "$bg" \
            -f rawvideo -pix_fmt bgra -s 3024x432 -r 60 -i pipe:0 -filter_complex "
            [0:v]format=rgba[bg];
            [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb,split[all][source];
            [all]scale=$convert[wide];
            [source]select='lt(n,240)+gte(n,540)',crop=1024:432:'if(lt(n,240),0,iw-ow)':0,
                setpts=N/(60*TB),scale=2048:864:flags=lanczos:$convert[close]" \
            -map '[wide]' "${encode[@]}" "$out/plow-dock.mp4" \
            -map '[close]' "${encode[@]}" "$out/plow-dock-close.mp4"
    verify "$out/plow-dock.mp4" 780
    verify "$out/plow-dock-close.mp4" 480
    exit 0
fi

capture_plow() {
    MISTLE_PLOW_FRAMES=/dev/fd/3 cargo test --locked -p platform-mac --lib \
        render::plow_pass::blade_carries_a_visible_bank_then_leaves_the_screen_and_the_snow_settles \
        -- --exact 3>&1 1>&2
}

# 120 pt/s at 2x and 60 fps gives four pixels per frame. Follow the cutting
# edge, stopping the camera at both ends. Both videos use all 400 frames.
encode=(-an -c:v libx264 -crf 12 -preset fast -pix_fmt yuv420p -movflags +faststart)
capture_plow | ffmpeg -v error -nostdin -loop 1 -framerate 60 \
    -i assets/art/wallpapers/winter/pine-valley/preview-night.jpg \
    -f rawvideo -pix_fmt bgra -s 1200x288 -r 60 -i pipe:0 \
    -filter_complex "
        [0:v]crop=1600:384:0:440,scale=1200:288,format=rgba[bg];
        [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb,split[wide][source];
        [source]crop=384:216:'clip(4*(n+1)-170,0,816)':72,
            scale=768:432:flags=lanczos,setpts=N/(30*TB)[close]" \
    -map '[wide]' "${encode[@]}" "$out/plow-60fps.mp4" \
    -map '[close]' -r 30 "${encode[@]}" "$out/plow-close.mp4"
for clip in "$out"/*.mp4; do
    verify "$clip" 400
done
