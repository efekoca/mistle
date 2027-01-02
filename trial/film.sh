#!/bin/bash
# What a user sees, as a film: snow on the windows, one of them moved, the menu, a snowball, the tree, the settings, Hide Everything Else and Esc. With the packages.
export QTWEBENGINE_DISABLE_SANDBOX=1
source /w/trial/common.sh
begin 1280x800; until_true 15 has "$(windows)" Mistle; sleep 1; pkill -TERM -x mistle-home
ask '{"type":"set_density","name":"Heavy"}' > /dev/null
echo "Milk, bread, two candles" > /tmp/list.txt; echo "Dear Santa," > /tmp/letter.txt
gnome-text-editor --standalone /tmp/letter.txt > /dev/null 2>&1 & sleep 3; place letter 70 330 520 330 > /dev/null
gnome-text-editor --standalone /tmp/list.txt > /dev/null 2>&1 & sleep 3; place list 690 190 480 300 > /dev/null; hand move 640 740; sleep 22
cast film 44 & F=$!; sleep 5; from=$SECONDS; at() { local left=$((from + $1 - SECONDS)); [ $left -le 0 ] || sleep $left; }
at 3; hand drag 930 212 860 290 1.8
at 8; menu 'b.menu.open(true); return 1' > /dev/null
at 11; choose 'Make a Snowball' > /dev/null
at 14; ask '{"type":"set_tree","tree":{"enabled":true,"star":true,"snow":true,"lights":"color","light_mode":"twinkle","ornaments":[1,7,11,2,5,6,9,4,1,8,3,12,10]}}' > /dev/null
at 19; choose 'Settings…' > /dev/null
at 27; pkill -TERM -x mistle-home
at 29; choose 'Hide Everything Else' > /dev/null
at 35; hand key 65307
wait $F; sleep 6; shot end; errors
