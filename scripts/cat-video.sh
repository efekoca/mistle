#!/bin/bash
# Record the snow pass without opening an overlay. Only BGRA rows go to fd 3.
set -euo pipefail
for tool in cargo ffmpeg ffprobe sips; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
cd "$(dirname "$0")/.."
mkdir -p target/review
out=$(mktemp -d "$PWD/target/review/cat-video.XXXXXX")
bg="$out/pine.png"
count="$out/frames"
trap 'rm -f "$bg" "$count"' EXIT
sips --matchTo "/System/Library/ColorSync/Profiles/Display P3.icc" -s format png \
    assets/art/wallpapers/winter/pine-valley/preview-night.jpg --out "$bg" >/dev/null
encode=(-an -c:v libx264 -crf 13 -preset fast -pix_fmt yuv420p -movflags +faststart
    -color_primaries smpte432 -color_trc iec61966-2-1 -colorspace bt709)
convert='out_color_matrix=bt709:out_range=tv,format=yuv420p'
verify() {
    local actual
    actual=$(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames \
        -of default=nw=1:nk=1 "$1")
    [[ $actual == "$2" ]] || { echo "$1 has $actual frames, expected $2" >&2; exit 1; }
    echo "$1"
}
for shot in ginger grey black white dock reduced states states-left bat pounce-hug startled pet carry; do
    glass=''
    x=224
    if [[ $shot == dock ]]; then
        # A neutral shelf disappears on the exact frame of the support change.
        glass=",drawbox=352:536:448:106:0x263754@0.68:fill:enable='lt(n,336)',drawbox=352:536:448:106:white@0.34:1:enable='lt(n,336)'"
        x=336
    elif [[ $shot == bat || $shot == pounce-hug || $shot == startled ]]; then
        x=96
    elif [[ $shot == pet ]]; then
        x=80
    elif [[ $shot == states* ]]; then
        x=304
    fi
    wide="$out/$shot.mp4"
    close="$out/$shot-close.mp4"
    MISTLE_CAT_SHOT="$shot" MISTLE_CAT_FRAMES=/dev/fd/3 MISTLE_CAT_COUNT="$count" \
        cargo test --locked -p platform-mac --lib render::visitor_pass::cat::video::record -- --exact 3>&1 1>&2 |
        ffmpeg -v error -nostdin -loop 1 -framerate 60 -i "$bg" \
            -f rawvideo -pix_fmt bgra -s 1152x648 -r 60 -i pipe:0 -filter_complex "
            [0:v]scale=1152:648:flags=lanczos,format=rgba$glass[bg];
            [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb,split[all][source];
            [all]scale=$convert[wide];
            [source]crop=544:306:$x:342,scale=1088:612:flags=lanczos:$convert[close]" \
            -map '[wide]' "${encode[@]}" "$wide" \
            -map '[close]' "${encode[@]}" "$close"
    expected=$(cat "$count")
    [[ $shot == states* || $expected == 480 ]]
    verify "$wide" "$expected"
    verify "$close" "$expected"
done
