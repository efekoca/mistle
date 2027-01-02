#!/bin/bash
# Whether a snowball is taken by a pointer that stays on the bare desktop, and what Mistle hears of it. "asked" has the shell look again by itself.
export WAYLAND_DEBUG=client
source /w/trial/common.sh
begin 1600x1000; unset WAYLAND_DEBUG; pkill -TERM -x mistle-home; sleep 1
for c in '{"type":"set_cat_enabled","enabled":false}' '{"type":"set_wind","name":"Calm"}'; do ask "$c" > /dev/null; done
at() { python3 -I -c 'import json,sys; print(*[round(b["x"]) for s in json.load(open(sys.argv[1]))["screens"].values() for b in s][:1])' "$(find ~/.config ~/.local -name objects.json | head -1)"; }
under() { js "(() => { const [x, y] = global.get_pointer(); const a = global.stage.get_actor_at_pos(1, x, y); const t = n => n ? (n.meta_window?.get_title?.() ?? t(n.get_parent())) : ''; return [Math.round(x), Math.round(y), a?.constructor.name, t(a)].join(' '); })()" 120; }
enters() { grep -a -c "wl_pointer.*\.enter(" "$OUT/shell.log"; }
pull() { # name, from x, to x
  local was=$(enters); hand glide $2 850 $2 990 0.4; sleep 1; say "  $1: $(under), entered $(($(enters) - was))"
  hand drag $2 990 $3 800 1; sleep 4; local now; now=$(at)
  if [ "$now" != "$2" ]; then say "ok    $1: $2 -> $now"; else say "FAIL  $1: $2 stays"; fi; }
try() { # name [look]: clears the desktop, and a new ball comes once the pointer rests on it
  ask '{"type":"remove_snowballs","all":true}' > /dev/null; sleep 1; hand move 1000 300; sleep 0.5; hand move 1000 500; sleep 0.5
  ask '{"type":"make_snowball"}' > /dev/null; sleep 3; [ -z "${2:-}" ] || { js 'Main.layoutManager.dummyCursor.queue_relayout()' > /dev/null; sleep 0.3; }
  local x; x=$(at); pull "$1" "$x" $((x + 300)); }
try empty; try again; try asked look
hand move 1200 500; sleep 0.5; pull "after a throw" "$(at)" 500
edit first.txt "first note"; sleep 3; place first 150 160 620 420 > /dev/null; hand move 400 400; sleep 1; try "with a window"
pkill -f gnome-text-editor; sleep 2; try "after it closed"
errors
