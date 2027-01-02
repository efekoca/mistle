#!/bin/bash
# A dock along the bottom, as Dash to Dock and Ubuntu's draw it: it catches snow.
source /w/trial/common.sh
D=org.gnome.shell.extensions.dash-to-dock; NAME=$(ls /usr/share/gnome-shell/extensions | grep -m1 "dock"); say "dock: $NAME"
settings; gsettings set org.gnome.shell enabled-extensions "['$NAME']"; login 1600x1000; ($MISTLE > "$OUT/first-start.log" 2>&1 &); until_true 12 noted; pkill -x mistle; logout
check "both are on" has "$(gsettings get org.gnome.shell enabled-extensions)" "'$NAME', '$UUID'"
gsettings set $D dock-position BOTTOM; gsettings set $D dock-fixed true; gsettings set $D extend-height ${WIDE:-false}; gsettings set $D autohide false; gsettings set $D intellihide false
gsettings set org.gnome.shell favorite-apps "['org.gnome.TextEditor.desktop', 'org.gnome.Extensions.desktop']"
: > "$OUT/shell.log"; login 1600x1000; check "it snows" until_true 10 snows
ask '{"type":"set_density","name":"Very heavy"}'; sleep 25; shot 1-dock
say "work area: $(js 'JSON.stringify(Main.layoutManager.getWorkAreaForMonitor(0))')"
gsettings set $D extend-height true; sleep 14; shot 2-wide; gsettings set $D dock-position LEFT; sleep 5; shot 3-left
choose "Hide Everything Else" > /dev/null; sleep 2.5; shot 4-hidden; hand key 65307; sleep 2; shot 5-back
errors
