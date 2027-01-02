#!/bin/bash
# What it takes without a graphics card: by thread, for Mistle and for GNOME, with snow and paused. And whether anything is stacked over and over.
source /w/trial/common.sh
python3 -c "from PIL import Image; Image.new('RGB', (1600, 1000), (150, 90, 60)).save('$OUT/mine.png')"
gsettings set org.gnome.desktop.background picture-options scaled; gsettings set org.gnome.desktop.background picture-uri "file://$OUT/mine.png"; gsettings set org.gnome.desktop.background picture-uri-dark "file://$OUT/mine.png"
begin 1600x1000; js 'imports.gi.St.Settings.get().uninhibit_animations()' > /dev/null; edit first.txt "first note"; sleep 3; place first 300 300 700 420 > /dev/null; sleep 5
threads() { for t in /proc/$1/task/*; do echo "$(basename $t) $(tr ' ' _ < $t/comm) $(sed 's/.*) //' $t/stat | awk '{ print $12 + $13 }')"; done | sort; }
used() { local p=$1; threads $p > /tmp/a; sleep 8; threads $p > /tmp/b; join /tmp/a /tmp/b | awk '{ d = ($5 - $3) * 10 / 8; n[$2] += d; all += d } END { printf "%d ms/s:", all; for (k in n) if (n[k] >= 4) printf " %s %d,", k, n[k]; print "" }'; }
M=$(pgrep -x mistle | head -1); G=$(pgrep -x gnome-shell | head -1); say "GNOME $VERSION, $(nproc) processors, $(grep -h "drawing on" "$OUT"/*.log | tail -1)"
js 'global.stacked = 0; global.count = global.display.connect("restacked", () => global.stacked++); global.drawn = 0; global.stage.connect("after-paint", () => global.drawn++); 0' > /dev/null
sleep 5; say "in 5 s: stacked anew $(js global.stacked), drawn $(js global.drawn)"
say "snow, Mistle $(used $M)"; say "snow, GNOME $(used $G)"
ask '{"type":"set_wallpaper","on":true}' > /dev/null; sleep 20; say "wallpaper, Mistle $(used $M)"; say "wallpaper, GNOME $(used $G)"; ask '{"type":"set_wallpaper","on":false}' > /dev/null; sleep 3
ask '{"type":"set_paused","paused":true}' > /dev/null; sleep 2; say "paused, Mistle $(used $M)"; say "paused, GNOME $(used $G)"; js 'global.drawn = 0; 0' > /dev/null; sleep 5; say "drawn in 5 s while paused: $(js global.drawn)"
errors
