#!/bin/bash
# Record the snow pass without opening an overlay. Only BGRA rows go to fd 3.
set -euo pipefail
for tool in cargo ffmpeg ffprobe sips; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
fps=30
strips=0
out=''
while [[ $# -gt 0 ]]; do
    case $1 in
        --fps) fps=$2; shift 2 ;;
        --strips) strips=1; shift ;;
        --out) mkdir -p "$2"; out=$(cd "$2" && pwd); shift 2 ;;
        --help) echo "Usage: $0 [--fps 15..60] [--strips] [--out DIR] [SHOT ...]"; exit ;;
        -*) echo "Unknown option $1" >&2; exit 1 ;;
        *) break ;;
    esac
done
[[ $fps =~ ^[1-6][0-9]$ && $fps -ge 15 && $fps -le 60 ]] || { echo "Expected 15..60 fps" >&2; exit 1; }
cd "$(dirname "$0")/.."
mkdir -p target/review
tmp=$(mktemp -d "$PWD/target/review/cat-video.XXXXXX")
out=${out:-$tmp}
bg="$tmp/pine.png"
count="$tmp/frames"
caption="$tmp/caption.png"
trap 'rm -f "$bg" "$count" "$caption"; rmdir "$tmp" 2>/dev/null || true' EXIT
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
if [[ $# -eq 0 ]]; then
    set -- ginger grey black white dock reduced states states-left bat pounce-hug startled pet carry \
        walk-rest turn-stand turn-sit drop-high drop-low stretch shake dusting
fi
for shot in "$@"; do
    glass=''
    label=','
    speed=1
    quiet=0
    inputs=()
    h=306
    x=224
    case $shot in
        dock)
            n=$((8 * fps))
            glass=",drawbox=352:536:448:106:0x263754@0.68:fill:enable='lt(n,$n)',drawbox=352:536:448:106:white@0.34:1:enable='lt(n,$n)'"
            x=336 ;;
        bat|pounce-hug|pounce-hug-left|startled) x=96 ;;
        pet) x=80 ;;
        carry|drop-low) x=208 ;;
        drop-high) x=208; h=648 ;;
        shake|dusting)
            x=64
            if [[ $shot == dusting ]]; then speed=16; quiet=10; else speed=40; quiet=4; fi
            swift scripts/cat-video-caption.swift "$speed" "$caption"
            inputs=(-i "$caption")
            label="[scene];[scene][2:v]overlay=80:358:format=rgb:enable='lt(t,$quiet)'," ;;
        states|states-left|turn-sit|turn-stand|stretch|walk-rest|lying|lying-left) x=304 ;;
        ginger|grey|black|white|reduced) ;;
        *) echo "Unknown shot $shot" >&2; exit 1 ;;
    esac
    wide="$out/$shot.mp4"
    close="$out/$shot-close.mp4"
    slow="$out/$shot-half.mp4"
    tiles=''
    extra=()
    if ((strips)); then
        mkdir -p "$out/$shot-strip"
        tiles="split[zoom][frames];[frames]tile=6x10:padding=2:color=0x101826[pages];[zoom]"
        extra=(-map '[pages]' -fps_mode passthrough -c:v png "$out/$shot-strip/%04d.png")
    fi
    MISTLE_CAT_SPEED="$speed" MISTLE_CAT_QUIET="$quiet" \
    MISTLE_CAT_SHOT="$shot" MISTLE_CAT_FPS="$fps" MISTLE_CAT_FRAMES=/dev/fd/3 MISTLE_CAT_COUNT="$count" \
        cargo test --locked -p platform-mac --lib render::visitor_pass::cat::video::record -- --exact 3>&1 1>&2 |
        ffmpeg -v error -nostdin -n -loop 1 -framerate "$fps" -i "$bg" \
            -f rawvideo -pix_fmt bgra -s 1152x648 -r "$fps" -i pipe:0 ${inputs[@]+"${inputs[@]}"} -filter_complex "
            [0:v]scale=1152:648:flags=lanczos,format=rgba$glass[bg];
            [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb${label}split[all][source];
            [all]scale=$convert[wide];
            [source]crop=544:$h:$x:$((648-h)),${tiles}scale=1088:$((2*h)):flags=lanczos:$convert,split[close][copy];
            [copy]setpts=2*PTS[slow]" \
            -map '[wide]' "${encode[@]}" "$wide" \
            -map '[close]' "${encode[@]}" "$close" \
            -map '[slow]' -r "$fps/2" "${encode[@]}" "$slow" ${extra[@]+"${extra[@]}"}
    expected=$(cat "$count")
    verify "$wide" "$expected"
    verify "$close" "$expected"
    verify "$slow" "$expected"
    if ((strips)); then
        pages=("$out/$shot-strip/"*.png)
        [[ ${#pages[@]} == $(((expected + 59) / 60)) ]]
    fi
done
