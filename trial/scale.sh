#!/bin/bash
# Two screens, then the first at 200 %; and the light of the wallpaper under the windows.
source /w/trial/common.sh
begin 1600x1000 1280x800
edit first.txt "first note"; sleep 3; place first 300 300 700 420 > /dev/null; sleep 12
layer() { js "global.get_window_actors().map(a => a.meta_window).filter(w => w.get_title()?.startsWith('front')).map(w => { const f = w.get_frame_rect(); return [f.x, f.y, f.width, f.height].join(' ') }).join(', ')"; }
check "one layer to a screen, as large as it is" has "$(layer)" "0 0 1600 1000, 1600 0 1280 800"; say "$(layer)"
shot 1-two; hand drag 640 322 1900 200 1.6; sleep 2.6; shot 2-across
timeout 10 python3 $T/screens.py ${TO:-2 1} 2>&1 | tee -a "$OUT/steps.txt"; sleep 2; place first 300 300 700 420 > /dev/null; sleep 12
say "at ${TO:-2 1}: $(layer)"; say "monitors: $(js 'JSON.stringify([Main.layoutManager.monitors.map(m => [m.x, m.y, m.width, m.height, m.geometry_scale]), [0,1].map(i => global.display.get_monitor_scale(i))])')"; shot 3-double
want=$(js "Main.layoutManager.monitors.map(m => [m.x, m.y, m.width, m.height].join(' ')).join(', ')" | cut -d'"' -f2)
check "the layers still fit" has "$(layer)" "$want"
at=$([ "$VERSION" -ge 49 ] && echo "500 330" || echo "700 340"); hand click $at; sleep 0.7; check "a click goes to the window" has "$(focus)" first
ask; errors
