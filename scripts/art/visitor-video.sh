#!/bin/bash
# Record the Metal visit offscreen. Use --window to cover the Dock approach with a browser.
set -euo pipefail
if [[ $# -gt 1 || ($# -eq 1 && "$1" != --dock && "$1" != --window) ]]; then
    echo "Usage: scripts/art/visitor-video.sh [--dock | --window]" >&2
    exit 1
fi
for tool in cargo ffmpeg ffprobe sips; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
cd "$(dirname "$0")/../.."
mkdir -p target/review
out=$(mktemp -d "$PWD/target/review/hesper-video.XXXXXX")
bg="$out/pine.png"
trap 'rm -f "$bg"' EXIT
encode=(-an -c:v libx264 -crf 13 -preset fast -pix_fmt yuv420p -movflags +faststart
    -color_primaries smpte432 -color_trc iec61966-2-1 -colorspace bt709)
convert='out_color_matrix=bt709:out_range=tv,format=yuv420p'
verify() {
    [[ $(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames \
        -of default=nw=1:nk=1 "$1") == "$2" ]] || { echo "$1 has the wrong number of frames" >&2; exit 1; }
    echo "$1"
}
# Stream only the raw pixels through descriptor 3. Keep cargo and the test
# harness on stderr, avoiding a multi-gigabyte intermediate file on disk.
if [[ $# -eq 1 ]]; then
    if [[ $1 == --window ]]; then
        export MISTLE_DOCK_WINDOW=1
    fi
    swift scripts/art/visitor-dock.swift assets/art/wallpapers/winter/pine-valley/16x10.heic "$bg"
    MISTLE_DOCK_FRAMES=/dev/fd/3 cargo test --locked -p platform-mac --lib \
        render::visitor_pass::physics::dock_footprints_and_the_visit_survive_a_window_over_the_lane \
        -- --exact 3>&1 1>&2 |
        ffmpeg -v error -nostdin -loop 1 -framerate 60 -i "$bg" \
            -f rawvideo -pix_fmt bgra -s 3024x432 -r 60 -i pipe:0 -filter_complex "
            [0:v]format=rgba[bg];
            [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb,split=3[all][source][ends];
            [all]scale=$convert[wide];
            [source]trim=start_frame=960:end_frame=1800,setpts=PTS-STARTPTS,
                crop=512:288:1260:52,scale=1024:576:flags=lanczos:$convert[close];
            [ends]select='lt(n,360)+between(n,2520,2879)',crop=512:288:'if(lt(n,360),0,iw-ow)':0,
                setpts=N/(60*TB),scale=1024:576:flags=lanczos:$convert[edges]" \
            -map '[wide]' "${encode[@]}" "$out/hesper-dock.mp4" \
            -map '[close]' "${encode[@]}" "$out/hesper-dock-close.mp4" \
            -map '[edges]' "${encode[@]}" "$out/hesper-dock-edges.mp4"
    verify "$out/hesper-dock.mp4" 3120
    verify "$out/hesper-dock-close.mp4" 840
    verify "$out/hesper-dock-edges.mp4" 720
    exit 0
fi
sips --matchTo "/System/Library/ColorSync/Profiles/Display P3.icc" -s format png \
    assets/art/wallpapers/winter/pine-valley/preview-night.jpg --out "$bg" >/dev/null
capture_visit() {
    MISTLE_VISITOR_FRAMES=/dev/fd/3 cargo test --locked -p platform-mac --lib \
        render::visitor_pass::arrival_greeting_and_exit -- --exact 3>&1 1>&2
}
input=(-v error -nostdin -loop 1 -framerate 60 -i "$bg"
    -f rawvideo -pix_fmt bgra -s 1152x648 -r 60 -i pipe:0)
composite="[0:v]scale=1152:648:flags=lanczos,format=rgba[bg];
        [bg][1:v]overlay=alpha=premultiplied:shortest=1:format=rgb"
# Walk 248.4 pt to x=185. Keep the camera still through the 3.8 s greeting.
offset='(35.2*(n+1)/60-248.4)'
follow="clip(3*(185+min(0,$offset)+max(0,$offset-35.2*3.8))-236,0,640)"
unset MISTLE_VISITOR_REDUCED
# The fixed camera plays the first five seconds of visible steps at half
# speed. Keep every original frame so the transfer of weight is visible.
capture_visit | ffmpeg "${input[@]}" -filter_complex "
    $composite,split=3[all][source][feet];
    [all]scale=$convert[wide];
    [source]crop=512:288:'$follow':360,
        scale=1024:576:flags=lanczos:$convert[close];
    [feet]trim=start_frame=120:end_frame=420,setpts=2*(PTS-STARTPTS),
        crop=320:108:96:540,scale=1280:432:flags=lanczos:$convert[trail]" \
    -map '[wide]' "${encode[@]}" "$out/hesper-60fps.mp4" \
    -map '[close]' "${encode[@]}" "$out/hesper-close.mp4" \
    -map '[trail]' -r 30 "${encode[@]}" "$out/hesper-footprints.mp4"
MISTLE_VISITOR_REDUCED=1 capture_visit | ffmpeg "${input[@]}" \
    -filter_complex "$composite,scale=$convert[wide]" \
    -map '[wide]' "${encode[@]}" "$out/hesper-reduced.mp4"
verify "$out/hesper-60fps.mp4" 1080
verify "$out/hesper-close.mp4" 1080
verify "$out/hesper-footprints.mp4" 300
verify "$out/hesper-reduced.mp4" 1440
