#!/bin/bash
# Launch at Login: Mistle starts while GNOME still does, as the session starts them together. Then with GNOME's extensions turned off.
source /w/trial/common.sh
begin 1600x1000; rm -f ~/.config/mistle/to-start
owned() { has "$(gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.NameHasOwner org.gnome.Shell 2>&1)" true; }
for wait in 0 0.1 0.2 0.3 0.5 0.8; do
  pkill -x mistle; logout; until_true 5 eval '! owned'
  G_MESSAGES_DEBUG= gnome-shell --headless --unsafe-mode --wayland --wayland-display=wayland-probe --virtual-monitor 1600x1000 >> "$OUT/shell.log" 2>&1 & SHELL_PID=$!
  for _ in $(seq 400); do owned && break; sleep 0.02; done; sleep $wait
  ($MISTLE >> "$OUT/agent.log" 2>&1 &); check "started $wait s after GNOME came, it snows" until_true 12 snows; sleep 1; check "one agent" test "$(pgrep -x mistle | wc -l)" = 1
done
shot 1-last; choose Quit > /dev/null; sleep 2
# Its last word is a notification, during which the session can end. Older GNOMEs start it themselves, without this surrounding.
if [ $VERSION -ge 49 ]; then (VK_ICD_FILENAMES=/nonexistent VK_DRIVER_FILES=/nonexistent $MISTLE >> "$OUT/agent.log" 2>&1 &)
  notes() { js 'Main.messageTray.getSources().flatMap(s => s.notifications).map(n => n.title).join(" | ")'; }; told() { has "$(notes)" "$1"; }
  check "without Vulkan it says so" until_true 8 told "graphics driver"; pkill -TERM -x mistle; sleep 1; check "and ends at once when it is told to" test "$(pgrep -x mistle | wc -l)" = 0; fi
gsettings set org.gnome.shell disable-user-extensions true; sleep 1; ($MISTLE >> "$OUT/agent.log" 2>&1 &)
notes() { js 'Main.messageTray.getSources().flatMap(s => s.notifications).map(n => n.title).join(" | ")'; }; told() { has "$(notes)" "$1"; }
check "with extensions off it says so" until_true 6 told "extensions are turned off"; shot 2-off; say "$(notes)"
pkill -TERM -x mistle; sleep 0.7; check "and ends when it is told to" test "$(pgrep -x mistle | wc -l)" = 0
gsettings set org.gnome.shell disable-user-extensions false; sleep 1.5; ($MISTLE >> "$OUT/agent.log" 2>&1 &); check "turned on again, it snows" until_true 12 snows
# Turned off by the user in GNOME's own list of what starts at login.
e=~/.config/autostart/app.getmistle.mistle.desktop; ask '{"type":"set_launch_at_login","on":true}' > /dev/null; sleep 0.5; check "Launch at Login is on" grep -q "enabled=true" $e
choose Quit > /dev/null; sleep 1.5; sed -i s/enabled=true/enabled=false/ $e; ($MISTLE >> "$OUT/agent.log" 2>&1 &); check "it snows once more" until_true 12 snows; sleep 1
check "what the user turned off stays off" grep -q "enabled=false" $e; check "and Mistle knows" has "$(KEEP=launch_at_login ask '{"type":"refresh"}')" "False"
check "Quit" has "$(choose Quit)" chosen; sleep 1; tail -5 "$OUT/agent.log" | tee -a "$OUT/steps.txt"; errors
