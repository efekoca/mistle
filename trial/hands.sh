#!/bin/bash
# New in 1.5.0: a sweep of the pointer alone makes a snowball, and a ball let go above another settles on it.
source /w/trial/common.sh
begin 1600x1000; y=997
for c in '{"type":"set_cat_enabled","enabled":false}' '{"type":"set_object_layer","layer":"front"}' '{"type":"set_automatic_weather","on":false}' '{"type":"set_wind","name":"Calm"}' '{"type":"set_density","name":"Very heavy"}' '{"type":"remove_snowballs","all":true}'; do ask "$c" > /dev/null; done
radii() { python3 -I -c 'import json,sys; print([(round(b["x"]), [round(r, 1) for r in b["radii"]]) for s in json.load(open(sys.argv[1]))["screens"].values() for b in s])' "$(find ~/.config ~/.local -name objects.json | head -1)"; }
pkill -TERM -x mistle-home; sleep 150; shot 0-snow; n=0
sweep() { # name, x, then the offsets and seconds
  local name=$1 x=$2 way=; shift 2; while [ $# -gt 0 ]; do way="$way $((x + $1)) $y $2"; shift 2; done
  hand glide $x 900 $x $y 0.25 $way; sleep 3.5; hand move 1200 300; sleep 2; shot "sweep-$name"; local said; said=$(ask); say "$name: $(radii)"
  has "$said" "'snowballs': {'loose': 1" && n=$((n + 1)); ask '{"type":"remove_snowballs","all":true}' > /dev/null; sleep 1
}
sweep short 200 90 0.36; sweep slow 420 170 1.7; sweep flick 700 170 0.14; sweep fro 980 60 0.28 0 0.28 60 0.28; sweep left 1400 -170 1.2
check "a sweep makes a snowball ($n of 5)" [ $n -ge 4 ]
ask '{"type":"make_snowball"}' > /dev/null; sleep 3; ask '{"type":"make_snowball"}' > /dev/null; sleep 3; say "two: $(radii)"
read -r ax ar bx br < <(radii | tr -dc '0-9., ' | tr ',' ' ' | awk '{print $1, int($2), $3, int($4)}')
hand glide $bx 900 $bx $((1000 - br)) 0.3; sleep 1; hand carry $bx $((1000 - br)) $bx 880 0.6 $((ax + 8)) $((1000 - 2 * ar - br - 26)) 1.0; sleep 5; hand move 1200 300; sleep 1; shot stacked
check "a ball let go above another settles on it" has "$(ask)" "'snowballs': {'loose': 0, 'snowmen': 1"; say "$(radii)"; errors
