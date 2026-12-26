#!/bin/bash
# The films, cut to the bottom of the screen and made small, with the sound.
cd "$(dirname "$0")/.."; which ffmpeg > /dev/null || brew install -q ffmpeg
mkdir -p films
for f in out/*.mov; do
    [[ -f $f ]] || continue
    ffmpeg -nostdin -v error -i "$f" -vf "crop=iw:trunc(ih*0.42/2)*2:0:ih-trunc(ih*0.42/2)*2" -c:v libx264 -crf 20 -preset veryfast -pix_fmt yuv420p -c:a aac -b:a 160k "films/$(basename "$f" .mov).mp4" && rm "$f"
done
cp out/*.log out/*.png films/ 2> /dev/null; ls -la films
