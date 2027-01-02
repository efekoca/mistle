#!/bin/bash
# When a snowball can be taken by hand: with and without a window on the desktop, with a jump or a soft way there, with either way of pulling.
source /w/trial/common.sh
begin 1600x1000; pkill -TERM -x mistle-home; sleep 1
for c in '{"type":"set_cat_enabled","enabled":false}' '{"type":"set_wind","name":"Calm"}'; do ask "$c" > /dev/null; done
at() { python3 -I -c 'import json,sys; print(*[round(b["x"]) for s in json.load(open(sys.argv[1]))["screens"].values() for b in s][:1])' "$(find ~/.config ~/.local -name objects.json | head -1)"; }
try() { # name, way there, way of pulling
  ask '{"type":"remove_snowballs","all":true}' > /dev/null; hand move 800 300; sleep 0.5; ask '{"type":"make_snowball"}' > /dev/null; sleep 3; local x; x=$(at)
  if [ $2 = jump ]; then hand move $x 990; else hand glide $x 850 $x 990 0.4; fi; sleep 1.5; shot "over-$1"
  if [ $3 = drag ]; then hand drag $x 990 $((x < 800 ? x + 200 : x - 200)) 800 1; else hand carry $x 990 $((x < 800 ? x + 200 : x - 200)) 800 1; fi; sleep 0.8; shot "held-$1"; sleep 4; local now; now=$(at)
  if [ "$now" != "$x" ]; then say "ok    $1: $x -> $now"; else say "FAIL  $1: $x stays"; fi
}
all() { try $1-jump-drag jump drag; try $1-soft-drag soft drag; try $1-jump-carry jump carry; try $1-soft-carry soft carry; }
all empty; say "focus: $(focus)"; hand click 400 400; sleep 1; all clicked
edit first.txt "first note"; sleep 3; place first 150 160 620 420 > /dev/null; all window; hand click 400 400; sleep 1; say "focus: $(focus)"; all focused
errors
