#!/bin/bash
# The hand on a snowball: the pointer over it, the drag, and who has the keyboard after it. Then the lock screen and Show Desktop.
source /w/trial/common.sh
begin 1600x1000
edit first.txt "first note"; sleep 3; place first 150 160 620 420 > /dev/null; hand click 400 400; sleep 1
hand move 1100 700; sleep 0.5; say "$(choose 'Make a Snowball')"; sleep 4; shot 1-ball
hand move 1100 984; sleep 1; shot 2-over; check "the keyboard stays with the window" has "$(focus)" first
(sleep 1.1; shot 3-held) & hand drag 1100 984 900 760 2; sleep 3.4; shot 4-dropped; check "after the drag too" has "$(focus)" first
check "and there is one ball" has "$(ask)" "'loose': 1"
js 'Main.sessionMode.pushMode("unlock-dialog")' > /dev/null; sleep 2; check "behind the lock screen there are no layers" lacks "$(windows)" "front 0"
js 'Main.sessionMode.popMode("unlock-dialog")' > /dev/null; sleep 3; check "after it, it snows again" snows; check "and the menu is back" lacks "$(menu 'return 1')" none; shot 5-unlocked
say "show desktop: $(js 'Main.wm; global.workspace_manager; Shell.WindowTracker.get_default(); (() => { const w = global.get_window_actors().map(a => a.meta_window).find(w => w.get_title()?.includes("first")); w.minimize(); return w.minimized; })()')"; sleep 1.5; shot 6-minimised
js '(() => { const w = global.get_window_actors().map(a => a.meta_window).find(w => w.get_title()?.includes("first")); w.unminimize(); w.focus(0); w.delete(0); return 1; })()' > /dev/null; sleep 1.5
check "with the last window gone nobody of ours has the keyboard" lacks "$(focus)" front
ask; errors
# Windows that close one after the other while they have the keyboard, with one left and with none.
for n in 1 2 3; do edit a$n.txt "a"; done; sleep 4; was=$(pgrep -x gnome-shell | head -1)
for n in 1 2 3 4; do js "global.display.focus_window?.delete(global.get_current_time())" > /dev/null; sleep 0.8; done
check "GNOME stands" test "$(pgrep -x gnome-shell | head -1)" = "$was"; check "and nobody of ours has the keyboard" lacks "$(focus)" front; check "and it snows" snows; errors
