#!/bin/bash
# New in 1.5.0: Kiri drawn live, in every size and coat, and what it takes while the pointer passes over a cat that walks.
source /w/trial/common.sh
begin 1600x1000; pkill -TERM -x mistle-home; sleep 1
for c in '{"type":"set_density","name":"Very light"}' '{"type":"set_wind","name":"Calm"}' '{"type":"set_automatic_weather","on":false}' '{"type":"remove_snowballs","all":true}' '{"type":"set_cat_enabled","enabled":true}' '{"type":"set_cozy_box","on":true}'; do ask "$c" > /dev/null; done
M=$(pgrep -x mistle | head -1); G=$(pgrep -x gnome-shell | head -1)
ticks() { sed 's/.*) //' /proc/$1/stat | awk '{ print $12 + $13 }'; }
used() { # name, then what goes on meanwhile for ten seconds
  local name=$1 m g; shift; m=$(ticks $M); g=$(ticks $G); js 'global.looks = 0; 0' > /dev/null; "$@"; say "$name: Mistle $(( $(ticks $M) - m )) ms/s, GNOME $(( $(ticks $G) - g )) ms/s, looked again $(js global.looks)"; }
sweep() { local way=; for _ in 1 2 3 4 5; do way="$way 1550 965 1 50 965 1"; done; hand glide 50 965 $way; sleep 10; }
js '(() => { const c = Main.layoutManager.dummyCursor, was = c.queue_relayout; global.looks = 0; c.queue_relayout = function () { global.looks++; was.call(this); }; return 1; })()' > /dev/null
sleep 20; shot arrived; used "still, pointer at rest" sleep 10
for size in 80 100 150 200; do
  ask "{\"type\":\"set_cat_size\",\"percent\":$size}" > /dev/null; sleep 5; shot "size-$size"
  check "$size% is kept" has "$(KEEP=cat_size ask)" "'cat_size': $size}"
  check "Mistle runs at $size%" runs
done
cast size-200 10; used "200%, pointer at rest" sleep 10; used "200%, pointer over the floor" sweep
for coat in grey black white ginger; do ask "{\"type\":\"set_cat_coat\",\"coat\":\"$coat\"}" > /dev/null; sleep 4; shot "coat-$coat"; done
ask '{"type":"set_cat_size","percent":100}' > /dev/null; sleep 2; used "100%, pointer at rest" sleep 10; used "100%, pointer over the floor" sweep
ask '{"type":"invite_hesper"}' > /dev/null; sleep 14; shot hesper
ask '{"type":"set_cat_enabled","enabled":false}' > /dev/null; sleep 3; used "no cat, pointer at rest" sleep 10; used "no cat, pointer over the floor" sweep
ask '{"type":"set_cat_enabled","enabled":true}' > /dev/null; sleep 15; shot again; check "Mistle still runs" runs; errors
