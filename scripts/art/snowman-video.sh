#!/bin/bash
# Stream the offscreen Metal test directly to the encoder.
set -euo pipefail
case "$#:${1-}" in
    0:) test=build_a_snowman_one_ball_at_a_time; name=snowman ;;
    1:--soft) test=soft::roll_lift_and_drop; name=snowball ;;
    1:--press) test=press::snow_compresses_at_both_joins; name=snow-press ;;
    1:--sweep) test=sweep::make_and_roll; name=sweep ;;
    1:--abort) test=sweep::pause_and_return; name=abort ;;
    *) echo "Usage: scripts/art/snowman-video.sh [--soft|--press|--sweep|--abort]" >&2; exit 1 ;;
esac
cd "$(dirname "$0")/../.."
mkdir -p target/review
out=$(mktemp -d "$PWD/target/review/snowman-video.XXXXXX")
bg="$out/pine.png"
trap 'rm -f "$bg"' EXIT
sips --matchTo "/System/Library/ColorSync/Profiles/Display P3.icc" -s format png \
    assets/art/wallpapers/winter/pine-valley/preview-night.jpg --out "$bg" >/dev/null
MISTLE_SNOWMAN_FRAMES=/dev/fd/3 cargo test --locked -p platform-mac --lib \
    "render::snowman_pass::$test" -- --exact 3>&1 1>&2 |
    ffmpeg -v error -nostdin -loop 1 -framerate 60 -i "$bg" \
        -f rawvideo -pix_fmt bgra -s 1440x810 -r 60 -i pipe:0 \
        -filter_complex '[0:v]scale=1440:810:flags=lanczos,format=rgba[bg];
            [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb,
            scale=out_color_matrix=bt709:out_range=tv,format=yuv420p' \
        -an -c:v libx264 -crf 13 -preset fast -movflags +faststart \
        -color_primaries smpte432 -color_trc iec61966-2-1 -colorspace bt709 "$out/$name.mp4"
[[ $(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames \
    -of default=nw=1:nk=1 "$out/$name.mp4") == 480 ]] || { echo "$name.mp4 has the wrong number of frames" >&2; exit 1; }
echo "$out/$name.mp4"
