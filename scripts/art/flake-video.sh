#!/bin/bash
# Capture the same seeded snowfall at each setting directly from Metal.
set -euo pipefail
cd "$(dirname "$0")/../.."
mkdir -p target/review
out=$(mktemp -d "$PWD/target/review/flake-video.XXXXXX")
bg="$out/pine.png"
chapters="$out/chapters.ffmeta"
trap 'rm -f "$bg" "$chapters"' EXIT
sips --matchTo "/System/Library/ColorSync/Profiles/Display P3.icc" -s format png \
    assets/art/wallpapers/winter/pine-valley/preview-night.jpg --out "$bg" >/dev/null
{
    echo ';FFMETADATA1'
    start=0
    for title in 'Natural' 'Subtle - Small' 'Rich - Small' 'Rich - Medium' 'Very light - Subtle - Small'; do
        printf '[CHAPTER]\nTIMEBASE=1/30\nSTART=%d\nEND=%d\ntitle=%s\n' "$start" "$((start + 120))" "$title"
        start=$((start + 120))
    done
} > "$chapters"
encode=(-map_chapters 2 -an -c:v libx264 -crf 13 -preset fast -movflags +faststart
        -force_key_frames 'expr:gte(t,n_forced*4)' -color_primaries smpte432
        -color_trc iec61966-2-1 -colorspace bt709)
MISTLE_FLAKE_FRAMES=/dev/fd/3 cargo test --locked -p platform-mac --lib \
    snow::crystals::a_retina_screen_at_each_snowflake_setting -- --exact 3>&1 1>&2 |
    ffmpeg -v error -nostdin -loop 1 -framerate 30 -i "$bg" \
        -f rawvideo -pix_fmt bgra -s 2880x1620 -r 30 -i pipe:0 -f ffmetadata -i "$chapters" \
        -filter_complex '[0:v]scale=2880:1620:flags=lanczos,format=rgba[bg];
            [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb,
            scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,split[full][sky];
            [sky]crop=960:540:1800:152[detail]' \
        -map '[full]' "${encode[@]}" "$out/flakes.mp4" \
        -map '[detail]' "${encode[@]}" "$out/flakes-close.mp4"
for movie in "$out/flakes.mp4" "$out/flakes-close.mp4"; do
    [[ $(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames \
        -of default=nw=1:nk=1 "$movie") == 600 ]] || { echo "$movie has the wrong number of frames" >&2; exit 1; }
    echo "$movie"
done
